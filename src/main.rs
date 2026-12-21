//! 小镇骑行 —— 纯 Rust 原生版：
//!   - 逻辑 / 物理 / 场景生成 / 软件 3D 渲染 / HUD / 输入 全部在 Rust 里完成
//!   - 不依赖 Three.js / WebGL / WASM，也不需要 GPU
//!   - 单个可执行文件，release 二进制远小于 20 MB

mod game;
mod math;
mod render;
mod scene;
mod world;

use game::{simulate_script, Game, Script};
use render::{save_png, Renderer};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use world::{Controls, DEFAULT_SEED};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Options {
    seed: u32,
    script: Script,
    screenshot: Option<String>,
    width: u32,
    height: u32,
    bench: bool,
    frames: u32,
    show_help: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: DEFAULT_SEED,
            script: Script::Spawn,
            screenshot: None,
            width: 1024,
            height: 640,
            bench: false,
            frames: 240,
            show_help: false,
        }
    }
}

fn usage() -> String {
    format!(
        "小镇骑行 v{VERSION} —— 纯 Rust 原生 3D 小镇骑行（软件渲染，无 Three.js）\n\
\n\
用法:\n\
  bike-town                              打开窗口游玩（W/S/A/D 或方向键，R 回到路口，Esc 退出）\n\
  bike-town --seed <N>                   指定小镇随机种子（默认 {DEFAULT_SEED}）\n\
\n\
无窗口模式:\n\
  bike-town --screenshot <out.png> [--script <spawn|ride|turn|crash>] [--width W --height H]\n\
                                         离线渲染一帧并保存 PNG（不需要显示器）\n\
  bike-town --bench [--frames N]         离线渲染 N 帧并输出平均帧耗时（默认 N=240）\n\
\n\
其他:\n\
  -h, --help                             显示帮助\n\
  -V, --version                          显示版本\n"
    )
}

fn parse_args() -> Result<Options, String> {
    let mut o = Options::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut next = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("参数 {name} 缺少取值"))
        };
        match a {
            "-h" | "--help" => o.show_help = true,
            "-V" | "--version" => {
                println!("bike-town {VERSION}");
                std::process::exit(0);
            }
            "--seed" => {
                let v = next("--seed")?;
                o.seed = v.parse().map_err(|_| format!("无效 seed: {v}"))?;
            }
            "--script" => {
                let v = next("--script")?;
                o.script = Script::from_name(&v).ok_or_else(|| {
                    format!("未知脚本: {v}（可选 spawn / ride / turn / crash）")
                })?;
            }
            "--screenshot" => {
                o.screenshot = Some(next("--screenshot")?);
            }
            "--width" => {
                let v = next("--width")?;
                o.width = v.parse().map_err(|_| format!("无效宽度: {v}"))?;
            }
            "--height" => {
                let v = next("--height")?;
                o.height = v.parse().map_err(|_| format!("无效高度: {v}"))?;
            }
            "--bench" => o.bench = true,
            "--frames" => {
                let v = next("--frames")?;
                o.frames = v.parse().map_err(|_| format!("无效帧数: {v}"))?;
            }
            other => return Err(format!("未知参数: {other}（用 --help 查看用法）")),
        }
        i += 1;
    }
    if o.width < 32 || o.height < 32 || o.width > 8192 || o.height > 8192 {
        return Err(format!("尺寸超出范围: {}x{}（允许 32..8192）", o.width, o.height));
    }
    Ok(o)
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("错误: {e}");
            std::process::exit(2);
        }
    };
    if opts.show_help {
        print!("{}", usage());
        return;
    }
    let result = if opts.bench {
        run_bench(&opts)
    } else if opts.screenshot.is_some() {
        run_screenshot(&opts)
    } else {
        run_window(&opts)
    };
    if let Err(e) = result {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

// ---------------- 无窗口：截图 ----------------
fn run_screenshot(opts: &Options) -> Result<(), String> {
    let width = opts.width as usize;
    let height = opts.height as usize;
    let mut game = Game::new(opts.seed);
    let t = simulate_script(&mut game, opts.script);
    let mut renderer = Renderer::new(width, height, &game.world);
    let aspect = width as f32 / height as f32;
    let cam = game.view(aspect);
    renderer.render(&game.world, &cam, game.now, &game.hud());
    let path = opts.screenshot.as_deref().unwrap();
    save_png(path, width, height, &renderer.fb)?;
    let p = &game.world.player;
    eprintln!(
        "[screenshot] {}x{} seed={} script={} t={:.2}s pos=({:.1}, {:.1}) speed={:.1} km/h road={} collisions={} -> {}",
        width,
        height,
        opts.seed,
        opts.script.name(),
        t,
        p.x,
        p.z,
        p.speed.abs() * 3.6,
        p.on_road,
        p.collisions,
        path
    );
    Ok(())
}

// ---------------- 无窗口：性能基准 ----------------
fn run_bench(opts: &Options) -> Result<(), String> {
    let width = opts.width as usize;
    let height = opts.height as usize;
    let frames = opts.frames.max(1);
    let mut game = Game::new(opts.seed);
    // 先加速到正常骑行速度，再测渲染开销
    for _ in 0..180 {
        game.step(
            1.0 / 60.0,
            Controls {
                throttle: 1.0,
                ..Default::default()
            },
        );
    }
    let mut renderer = Renderer::new(width, height, &game.world);
    let aspect = width as f32 / height as f32;
    for _ in 0..3 {
        let cam = game.view(aspect);
        renderer.render(&game.world, &cam, game.now, &game.hud());
    }
    let t0 = Instant::now();
    for _ in 0..frames {
        game.step(
            1.0 / 60.0,
            Controls {
                throttle: 1.0,
                ..Default::default()
            },
        );
        let cam = game.view(aspect);
        renderer.render(&game.world, &cam, game.now, &game.hud());
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let per = total_ms / frames as f64;
    println!(
        "[bench] {}x{}  seed={}  frames={}  {:.2} ms/frame  ({:.1} fps)  physics + software render",
        width,
        height,
        opts.seed,
        frames,
        per,
        1000.0 / per
    );
    Ok(())
}

// ---------------- 窗口模式 ----------------
#[derive(Default)]
struct Keys {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

impl Keys {
    fn controls(&self) -> Controls {
        Controls {
            throttle: if self.up { 1.0 } else { 0.0 },
            brake: if self.down { 1.0 } else { 0.0 },
            steer: (if self.right { 1.0 } else { 0.0 }) - (if self.left { 1.0 } else { 0.0 }),
        }
    }
    fn clear(&mut self) {
        self.up = false;
        self.down = false;
        self.left = false;
        self.right = false;
    }
}

struct WindowState {
    window: Rc<Window>,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    renderer: Renderer,
    game: Game,
    last: Instant,
    keys: Keys,
    surface_size: (u32, u32),
}

/// 把渲染内部分辨率限制在最长边 1280 像素左右（高分屏/大窗口时自动降采样，再放大显示）。
fn render_size(ww: u32, wh: u32) -> (usize, usize) {
    let max_dim = ww.max(wh).max(1) as f32;
    let scale = (1280.0 / max_dim).min(1.0);
    let rw = ((ww as f32 * scale) as u32).max(320) as usize;
    let rh = ((wh as f32 * scale) as u32).max(200) as usize;
    (rw, rh)
}

struct App {
    seed: u32,
    state: Option<WindowState>,
}

impl App {
    fn new(seed: u32) -> Self {
        Self { seed, state: None }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("小镇骑行 — Pure Rust（软件渲染）")
            .with_inner_size(LogicalSize::new(1024.0, 640.0))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("创建窗口失败: {e}");
                event_loop.exit();
                return;
            }
        };
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("初始化显示上下文失败: {e}");
                event_loop.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("创建绘图表面失败: {e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let (rw, rh) = render_size(size.width.max(1), size.height.max(1));
        let game = Game::new(self.seed);
        let renderer = Renderer::new(rw, rh, &game.world);
        window.request_redraw();
        self.state = Some(WindowState {
            window,
            _context: context,
            surface,
            renderer,
            game,
            last: Instant::now(),
            keys: Keys::default(),
            surface_size: (0, 0),
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(false) => {
                if let Some(st) = &mut self.state {
                    st.keys.clear();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let Some(st) = &mut self.state else { return };
                if let PhysicalKey::Code(code) = event.physical_key {
                    let pressed = event.state == ElementState::Pressed;
                    match code {
                        KeyCode::Escape => {
                            if pressed {
                                event_loop.exit();
                            }
                        }
                        KeyCode::KeyW | KeyCode::ArrowUp => st.keys.up = pressed,
                        KeyCode::KeyS | KeyCode::ArrowDown => st.keys.down = pressed,
                        KeyCode::KeyA | KeyCode::ArrowLeft => st.keys.left = pressed,
                        KeyCode::KeyD | KeyCode::ArrowRight => st.keys.right = pressed,
                        KeyCode::KeyR => {
                            if pressed {
                                st.game.reset();
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(st) = &mut self.state {
                    if let (Some(w), Some(h)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                    {
                        if let Err(e) = st.surface.resize(w, h) {
                            eprintln!("resize surface: {e}");
                        } else {
                            st.surface_size = (size.width, size.height);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(st) = &mut self.state {
                    render_window_frame(st);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(st) = &self.state else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        // 约 60fps 限速
        let target = st.last + Duration::from_secs_f32(1.0 / 60.0);
        let now = Instant::now();
        if now < target {
            event_loop.set_control_flow(ControlFlow::WaitUntil(target));
        } else {
            event_loop.set_control_flow(ControlFlow::Poll);
            st.window.request_redraw();
        }
    }
}

fn render_window_frame(st: &mut WindowState) {
    let now_i = Instant::now();
    let dt = (now_i - st.last).as_secs_f32().clamp(0.0, 0.05);
    st.last = now_i;

    st.game.step(dt, st.keys.controls());

    let size = st.window.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let (Some(w_nz), Some(h_nz)) = (
        NonZeroU32::new(size.width),
        NonZeroU32::new(size.height),
    ) else {
        return;
    };
    if st.surface_size != (size.width, size.height) {
        if let Err(e) = st.surface.resize(w_nz, h_nz) {
            eprintln!("resize surface: {e}");
            return;
        }
        st.surface_size = (size.width, size.height);
    }

    let (rw, rh) = render_size(size.width, size.height);
    st.renderer.resize(rw, rh);
    let aspect = rw as f32 / rh as f32;
    let cam = st.game.view(aspect);
    let hud = st.game.hud();
    st.renderer.render(&st.game.world, &cam, st.game.now, &hud);

    let mut buffer = match st.surface.buffer_mut() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("获取像素缓冲失败: {e}");
            return;
        }
    };
    let (ww, wh) = (size.width as usize, size.height as usize);
    let fb = &st.renderer.fb;
    if ww == rw && wh == rh {
        buffer.copy_from_slice(fb);
    } else {
        for y in 0..wh {
            let sy = (y * rh / wh).min(rh - 1);
            let src_row = &fb[sy * rw..(sy + 1) * rw];
            let dst_row = &mut buffer[y * ww..(y + 1) * ww];
            if ww == rw {
                dst_row.copy_from_slice(src_row);
            } else {
                for x in 0..ww {
                    dst_row[x] = src_row[(x * rw / ww).min(rw - 1)];
                }
            }
        }
    }
    if let Err(e) = buffer.present() {
        eprintln!("显示失败: {e}");
    }
}

fn run_window(opts: &Options) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("初始化事件循环失败: {e}"))?;
    // 让窗口持续刷新
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(opts.seed);
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("事件循环运行失败: {e}"))
}
