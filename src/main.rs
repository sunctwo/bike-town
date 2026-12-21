//! 坦克进学校 —— 纯 Rust 原生 3D 反差小游戏：
//!   - 开坦克逛校园、开炮；建筑由可破坏砖块组成，炸碎后永久保留缺口
//!   - 全部逻辑/物理/场景/软件 3D 渲染/HUD 都在 Rust 里，无 Three.js / WebGL / GPU
//!   - 单个可执行文件，release 体积远小于 20 MB

mod game;
mod math;
mod objectives;
mod render;
mod scene;
mod world;

use game::{simulate_script, Game, Script};
use render::{save_png, Renderer};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use world::{Controls, ShellKind, DEFAULT_SEED};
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
    ssaa: usize,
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
            ssaa: 2,
            bench: false,
            frames: 240,
            show_help: false,
        }
    }
}

fn usage() -> String {
    format!(
        "坦克进学校 PRO v{VERSION} —— 纯 Rust 原生 3D 反差游戏（软件渲染，无 Three.js / 无 WebGL / 无 GPU）\n\
\n\
玩法:\n\
  10 栋可破坏建筑、60+ 可撞毁道具、7 辆可炸毁车辆；墙体/道具/车辆/焦痕/瓦砾全部永久保留。\n\
  6 个阶段目标 + 得分 + 小地图 + 3 种机位 + HE / AP 穿甲弹 / 车载机枪。\n\
\n\
用法:\n\
  tank-school                            打开窗口游玩\n\
  tank-school --seed <N>                 指定随机种子（默认 {DEFAULT_SEED}）\n\
\n\
操作:\n\
  W / S 或 ↑ / ↓    前进 / 后退\n\
  A / D 或 ← / →    车体转向\n\
  Q / E             旋转炮塔\n\
  Space / J / Enter 主炮开火（HE 高爆 / AP 穿甲）\n\
  F                 车载机枪连射\n\
  1 / 2 / Tab       切换弹种：1=HE，2=AP，Tab 循环\n\
  C                 切换机位：追尾 / 炮瞄瞄准镜 / 环绕\n\
  M                 小地图开关\n\
  R                 重置坦克位置（墙、树、车、焦痕全部保留）\n\
  Esc               暂停 / 继续（暂停时按 Q 退出）\n\
\n\
抗锯齿:\n\
  默认 2×2 超采样（SSAA，每像素 4 个采样点）+ 地面解析覆盖率 AA；--ssaa 1 关闭（更快）\n\
\n\
无窗口模式:\n\
  tank-school --screenshot <out.png> [--script <spawn|drive|fire|breach|ap|smash|tour>] [--width W --height H] [--ssaa 1|2]\n\
  tank-school --bench [--frames N] [--ssaa 1|2]\n"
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
                println!("tank-school {VERSION}");
                std::process::exit(0);
            }
            "--seed" => {
                let v = next("--seed")?;
                o.seed = v.parse().map_err(|_| format!("无效 seed: {v}"))?;
            }
            "--script" => {
                let v = next("--script")?;
                o.script = Script::from_name(&v).ok_or_else(|| {
                    format!("未知脚本: {v}（可选 spawn / drive / fire / breach / ap / smash / tour）")
                })?;
            }
            "--screenshot" => o.screenshot = Some(next("--screenshot")?),
            "--width" => {
                let v = next("--width")?;
                o.width = v.parse().map_err(|_| format!("无效宽度: {v}"))?;
            }
            "--height" => {
                let v = next("--height")?;
                o.height = v.parse().map_err(|_| format!("无效高度: {v}"))?;
            }
            "--ssaa" => {
                let v = next("--ssaa")?;
                o.ssaa = v.parse().map_err(|_| format!("无效 ssaa: {v}"))?;
                if !(1..=4).contains(&o.ssaa) {
                    return Err(format!("ssaa 超出范围: {}（允许 1..4）", o.ssaa));
                }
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

fn run_screenshot(opts: &Options) -> Result<(), String> {
    let width = opts.width as usize;
    let height = opts.height as usize;
    let mut game = Game::new(opts.seed);
    let t = simulate_script(&mut game, opts.script);
    let mut renderer = Renderer::with_ss(width, height, opts.ssaa, &mut game.world);
    let aspect = width as f32 / height as f32;
    let cam = game.view(aspect);
    let hud = game.hud();
    renderer.render(&mut game.world, &cam, game.now, &hud);
    let path = opts.screenshot.as_deref().unwrap();
    save_png(path, width, height, &renderer.fb)?;
    let tank = &game.world.tank;
    eprintln!(
        "[screenshot] {}x{} seed={} ssaa={} script={} t={:.2}s tank=({:.1},{:.1}) speed={:.1}km/h fired={} explosions={} walls_broken={}/{} props={} vehicles={} ap={} rubble={} fx={} cam={} -> {}",
        width,
        height,
        opts.seed,
        opts.ssaa,
        opts.script.name(),
        t,
        tank.x,
        tank.z,
        tank.speed.abs() * 3.6,
        game.world.shells_fired,
        game.world.explosions,
        game.world.walls_broken,
        game.world.total_blocks,
        game.world.props_destroyed,
        game.world.vehicles_destroyed,
        game.world.ap_pierces,
        game.world.rubble.len(),
        game.world.fx.len(),
        game.cam_mode.label(),
        path
    );
    Ok(())
}

fn run_bench(opts: &Options) -> Result<(), String> {
    let width = opts.width as usize;
    let height = opts.height as usize;
    let frames = opts.frames.max(1);
    let mut game = Game::new(opts.seed);
    // 先开到主楼前并开一炮，让场景里有破坏、碎片和烟
    for _ in 0..70 {
        game.step(1.0 / 60.0, Controls { throttle: 1.0, ..Default::default() });
    }
    for i in 0..120 {
        game.step(
            1.0 / 60.0,
            Controls { throttle: 0.0, fire: i == 0 || i == 60, ..Default::default() },
        );
    }
    let mut renderer = Renderer::with_ss(width, height, opts.ssaa, &mut game.world);
    let aspect = width as f32 / height as f32;
    for _ in 0..3 {
        let cam = game.view(aspect);
        let hud = game.hud();
        renderer.render(&mut game.world, &cam, game.now, &hud);
    }
    let t0 = Instant::now();
    for _ in 0..frames {
        game.step(
            1.0 / 60.0,
            Controls { throttle: 0.0, fire: true, ..Default::default() },
        );
        let cam = game.view(aspect);
        let hud = game.hud();
        renderer.render(&mut game.world, &cam, game.now, &hud);
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let per = total_ms / frames as f64;
    println!(
        "[bench] {}x{}  ssaa={}x  seed={}  frames={}  {:.2} ms/frame  ({:.1} fps)  physics + destruction + software render",
        width,
        height,
        opts.ssaa,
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
    q: bool,
    e: bool,
    fire: bool,
    mg: bool,
}

impl Keys {
    fn controls(&self) -> Controls {
        Controls {
            throttle: (if self.up { 1.0 } else { 0.0 }) - (if self.down { 1.0 } else { 0.0 }),
            steer: (if self.right { 1.0 } else { 0.0 }) - (if self.left { 1.0 } else { 0.0 }),
            turret: (if self.e { 1.0 } else { 0.0 }) - (if self.q { 1.0 } else { 0.0 }),
            fire: self.fire,
            mg: self.mg,
        }
    }
    fn clear(&mut self) {
        *self = Self::default();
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

fn render_size(ww: u32, wh: u32) -> (usize, usize) {
    let max_dim = ww.max(wh).max(1) as f32;
    let scale = (1280.0 / max_dim).min(1.0);
    let rw = ((ww as f32 * scale) as u32).max(320) as usize;
    let rh = ((wh as f32 * scale) as u32).max(200) as usize;
    (rw, rh)
}

struct App {
    seed: u32,
    ssaa: usize,
    state: Option<WindowState>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("坦克进学校 PRO — Pure Rust（软件渲染）")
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
        let mut game = Game::new(self.seed);
        let renderer = Renderer::with_ss(rw, rh, self.ssaa, &mut game.world);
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
                    // 暂停时只响应 Esc 恢复 / Q 退出
                    if st.game.paused {
                        if pressed {
                            match code {
                                KeyCode::Escape | KeyCode::KeyP => {
                                    st.game.toggle_pause();
                                    st.keys.clear();
                                }
                                KeyCode::KeyQ => event_loop.exit(),
                                _ => {}
                            }
                        }
                        return;
                    }
                    match code {
                        KeyCode::Escape | KeyCode::KeyP => {
                            if pressed {
                                st.game.toggle_pause();
                                st.keys.clear();
                            }
                        }
                        KeyCode::KeyW | KeyCode::ArrowUp => st.keys.up = pressed,
                        KeyCode::KeyS | KeyCode::ArrowDown => st.keys.down = pressed,
                        KeyCode::KeyA | KeyCode::ArrowLeft => st.keys.left = pressed,
                        KeyCode::KeyD | KeyCode::ArrowRight => st.keys.right = pressed,
                        KeyCode::KeyQ => st.keys.q = pressed,
                        KeyCode::KeyE => st.keys.e = pressed,
                        KeyCode::Space | KeyCode::KeyJ | KeyCode::Enter => st.keys.fire = pressed,
                        KeyCode::KeyF => st.keys.mg = pressed,
                        KeyCode::Digit1 => {
                            if pressed {
                                st.game.set_shell(ShellKind::He);
                            }
                        }
                        KeyCode::Digit2 => {
                            if pressed {
                                st.game.set_shell(ShellKind::Ap);
                            }
                        }
                        KeyCode::Tab => {
                            if pressed {
                                st.game.cycle_shell();
                            }
                        }
                        KeyCode::KeyC => {
                            if pressed {
                                st.game.cycle_camera();
                            }
                        }
                        KeyCode::KeyM => {
                            if pressed {
                                st.game.toggle_minimap();
                            }
                        }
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
    let controls = if st.game.paused { Controls::default() } else { st.keys.controls() };
    st.game.step(dt, controls);

    let size = st.window.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let (Some(w_nz), Some(h_nz)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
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
    st.renderer.render(&mut st.game.world, &cam, st.game.now, &hud);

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
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App { seed: opts.seed, ssaa: opts.ssaa, state: None };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("事件循环运行失败: {e}"))
}
