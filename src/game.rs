//! 游戏状态、第三人称相机跟随、HUD 数据与演示脚本（供无窗口截图/基准使用）。

use crate::math::Vec3;
use crate::render::{Camera, HudState};
use crate::scene::noise1;
use crate::world::{Controls, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Spawn,
    Ride,
    Turn,
    Crash,
}

impl Script {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "spawn" => Some(Self::Spawn),
            "ride" | "riding" => Some(Self::Ride),
            "turn" | "turning" => Some(Self::Turn),
            "crash" => Some(Self::Crash),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Ride => "ride",
            Self::Turn => "turn",
            Self::Crash => "crash",
        }
    }

    pub fn duration(self) -> f32 {
        match self {
            Self::Spawn => 0.5,
            Self::Ride => 4.0,
            Self::Turn => 4.5,
            Self::Crash => 6.0,
        }
    }

    /// 返回脚本在 t 秒时的输入。
    pub fn controls(self, t: f32) -> Controls {
        match self {
            Self::Spawn => Controls::default(),
            Self::Ride => Controls {
                throttle: 1.0,
                ..Default::default()
            },
            Self::Turn => {
                if t < 3.0 {
                    Controls { throttle: 1.0, ..Default::default() }
                } else if t < 3.55 {
                    Controls { throttle: 1.0, steer: 1.0, ..Default::default() }
                } else {
                    Controls { throttle: 1.0, ..Default::default() }
                }
            }
            Self::Crash => {
                // 先直行，再左转扎进街区里的房子
                if t < 1.0 {
                    Controls { throttle: 1.0, ..Default::default() }
                } else if t < 1.55 {
                    Controls { throttle: 1.0, steer: -1.0, ..Default::default() }
                } else {
                    Controls { throttle: 1.0, ..Default::default() }
                }
            }
        }
    }
}

pub struct Game {
    pub world: World,
    cam_pos: Vec3,
    cam_look: Vec3,
    fov: f32,
    pub now: f32,
    help_timer: f32,
    help_alpha: f32,
    crash_timer: f32,
    shown_collisions: u32,
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let world = World::new(seed);
        let mut g = Self {
            world,
            cam_pos: Vec3::ZERO,
            cam_look: Vec3::ZERO,
            fov: 62.0,
            now: 0.0,
            help_timer: 7.0,
            help_alpha: 1.0,
            crash_timer: 0.0,
            shown_collisions: 0,
        };
        g.snap_camera();
        g
    }

    pub fn reset(&mut self) {
        self.world.reset_player();
        self.shown_collisions = 0;
        self.crash_timer = 0.0;
        self.snap_camera();
    }

    fn snap_camera(&mut self) {
        let p = &self.world.player;
        let back = 5.2 + p.speed * 0.12;
        let hgt = 2.5 + p.speed * 0.05;
        let (sh, ch) = p.heading.sin_cos();
        self.cam_pos = Vec3::new(p.x + sh * back, hgt, p.z + ch * back);
        self.cam_look = Vec3::new(p.x, 1.0, p.z);
        self.fov = 62.0 + p.speed.abs() * 0.9;
    }

    pub fn step(&mut self, dt: f32, controls: Controls) {
        let dt = dt.clamp(0.0, 0.05);
        self.now += dt;

        // 帮助卡：7 秒自动淡出，踩油门/刹车立刻淡出
        if controls.throttle > 0.0 || controls.brake > 0.0 {
            self.help_timer = 0.0;
        } else {
            self.help_timer = (self.help_timer - dt).max(0.0);
        }
        let help_target = if self.help_timer > 0.0 { 1.0 } else { 0.0 };
        self.help_alpha += (help_target - self.help_alpha) * (dt * 2.5).min(1.0);
        if (self.help_alpha - help_target).abs() < 0.004 {
            self.help_alpha = help_target;
        }

        self.world.update(dt, controls);
        let p = &self.world.player;
        if p.collisions > self.shown_collisions {
            self.shown_collisions = p.collisions;
            self.crash_timer = 1.6;
        } else if self.crash_timer > 0.0 {
            self.crash_timer = (self.crash_timer - dt).max(0.0);
        }

        // 第三人称跟随相机（与 v0.1.0 手感一致）
        let back = 5.2 + p.speed * 0.12;
        let hgt = 2.5 + p.speed * 0.05;
        let (sh, ch) = p.heading.sin_cos();
        let desired = Vec3::new(p.x + sh * back, hgt, p.z + ch * back);
        let a = 1.0 - (-dt * 4.5).exp();
        self.cam_pos = self.cam_pos.lerp(desired, a);
        let look_t = Vec3::new(p.x, 1.0, p.z);
        let b = 1.0 - (-dt * 6.0).exp();
        self.cam_look = self.cam_look.lerp(look_t, b);
        let fov_t = 62.0 + p.speed.abs() * 0.9;
        self.fov += (fov_t - self.fov) * (dt * 4.0).min(1.0);
    }

    pub fn view(&self, aspect: f32) -> Camera {
        let p = &self.world.player;
        let mut eye = self.cam_pos;
        let bump = p.bump;
        if bump > 0.02 {
            eye.x += noise1(self.now * 9.0 + 0.3) * bump * 0.15;
            eye.y += noise1(self.now * 7.0 + 2.1) * bump * 0.10;
        }
        Camera::look_at(eye, self.cam_look, self.fov.clamp(40.0, 100.0), aspect)
    }

    pub fn hud(&self) -> HudState {
        let p = &self.world.player;
        HudState {
            speed_kmh: (p.speed.abs() * 3.6).round() as u32,
            odo_m: p.odo.round() as u32,
            on_road: p.on_road,
            help_alpha: self.help_alpha,
            crash_alpha: (self.crash_timer / 0.45).clamp(0.0, 1.0),
        }
    }
}

/// 无窗口演示：按固定 60Hz 推进脚本。`Crash` 在首次碰撞后 0.18s 自动停下以便截到提示。
pub fn simulate_script(game: &mut Game, script: Script) -> f32 {
    let dt = 1.0 / 60.0;
    let total = script.duration();
    let mut t = 0.0f32;
    let mut prev_col = game.world.player.collisions;
    let mut crash_at: Option<f32> = None;
    while t < total - 1e-6 {
        let c = script.controls(t);
        game.step(dt, c);
        t += dt;
        if script == Script::Crash {
            let col = game.world.player.collisions;
            if crash_at.is_none() && col > prev_col {
                crash_at = Some(t);
            }
            prev_col = col;
            if let Some(ct) = crash_at {
                if t >= ct + 0.18 {
                    break;
                }
            }
        }
    }
    game.now
}
