//! 游戏状态：坦克第三人称相机、HUD 数据、演示脚本（无窗口截图/基准用）。

use crate::math::Vec3;
use crate::render::{Camera, HudState};
use crate::scene::noise1;
use crate::world::{Controls, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Spawn,
    Drive,
    Fire,
    Breach,
}

impl Script {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "spawn" => Some(Self::Spawn),
            "drive" => Some(Self::Drive),
            "fire" | "boom" => Some(Self::Fire),
            "breach" | "destroy" => Some(Self::Breach),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Drive => "drive",
            Self::Fire => "fire",
            Self::Breach => "breach",
        }
    }
    pub fn duration(self) -> f32 {
        match self {
            Self::Spawn => 0.5,
            Self::Drive => 2.4,
            Self::Fire => 4.0,
            Self::Breach => 6.0,
        }
    }
    pub fn controls(self, t: f32) -> Controls {
        match self {
            Self::Spawn => Controls::default(),
            Self::Drive => Controls { throttle: 1.0, ..Default::default() },
            Self::Fire => Controls { fire: t >= 0.25, ..Default::default() },
            Self::Breach => {
                let fire = (0.25..0.32).contains(&t)
                    || (1.15..1.22).contains(&t)
                    || (2.05..2.12).contains(&t);
                let turret = if (0.80..0.90).contains(&t) {
                    1.0
                } else if (1.65..1.85).contains(&t) {
                    -1.0
                } else {
                    0.0
                };
                Controls { fire, turret, ..Default::default() }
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
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let world = World::new(seed);
        let mut g = Self {
            world,
            cam_pos: Vec3::ZERO,
            cam_look: Vec3::ZERO,
            fov: 60.0,
            now: 0.0,
            help_timer: 8.0,
            help_alpha: 1.0,
        };
        g.snap_camera();
        g
    }

    /// 只重置坦克；被炸碎的墙不会恢复。
    pub fn reset(&mut self) {
        self.world.reset_tank();
        self.snap_camera();
    }

    fn camera_targets(t: &crate::world::Tank) -> (Vec3, Vec3) {
        let (sh, ch) = t.heading.sin_cos();
        let back = 9.4 + t.speed * 0.22;
        let hgt = 4.4 + t.speed * 0.06;
        let lateral = 2.1f32;
        // right = (cos h, sin h)
        let eye = Vec3::new(
            t.x + sh * back + ch * lateral,
            hgt,
            t.z + ch * back + sh * lateral,
        );
        let look = Vec3::new(
            t.x + sh * 3.2 + ch * 0.5,
            1.65,
            t.z - ch * 3.2 + sh * 0.5,
        );
        (eye, look)
    }

    fn snap_camera(&mut self) {
        let t = &self.world.tank;
        let (eye, look) = Self::camera_targets(t);
        self.cam_pos = eye;
        self.cam_look = look;
        self.fov = 60.0 + t.speed.abs() * 0.5;
    }

    pub fn step(&mut self, dt: f32, controls: Controls) {
        let dt = dt.clamp(0.0, 0.05);
        self.now += dt;

        // 帮助卡：有操作就淡出，8 秒自动消失
        let active = controls.throttle.abs() > 0.01
            || controls.steer.abs() > 0.01
            || controls.turret.abs() > 0.01
            || controls.fire;
        if active {
            self.help_timer = 0.0;
        } else {
            self.help_timer = (self.help_timer - dt).max(0.0);
        }
        let help_target = if self.help_timer > 0.0 { 1.0 } else { 0.0 };
        let help_rate = if active { 6.0 } else { 2.5 };
        self.help_alpha += (help_target - self.help_alpha) * (dt * help_rate).min(1.0);
        if (self.help_alpha - help_target).abs() < 0.004 {
            self.help_alpha = help_target;
        }

        self.world.update(dt, controls);

        let t = &self.world.tank;
        let (desired, look_t) = Self::camera_targets(t);
        let a = 1.0 - (-dt * 4.2).exp();
        self.cam_pos = self.cam_pos.lerp(desired, a);
        let b = 1.0 - (-dt * 6.0).exp();
        self.cam_look = self.cam_look.lerp(look_t, b);
        let fov_t = 60.0 + t.speed.abs() * 0.5;
        self.fov += (fov_t - self.fov) * (dt * 4.0).min(1.0);
    }

    pub fn view(&self, aspect: f32) -> Camera {
        let mut eye = self.cam_pos;
        let sh = self.world.shake;
        if sh > 0.01 {
            eye.x += noise1(self.now * 9.0 + 0.3) * sh * 0.22;
            eye.y += noise1(self.now * 7.0 + 2.1) * sh * 0.16;
        }
        Camera::look_at(eye, self.cam_look, self.fov.clamp(40.0, 100.0), aspect)
    }

    pub fn hud(&self) -> HudState {
        let t = &self.world.tank;
        HudState {
            speed_kmh: (t.speed.abs() * 3.6).round() as u32,
            shells: self.world.shells_fired,
            walls_broken: self.world.walls_broken,
            cooldown: t.cooldown,
            help_alpha: self.help_alpha,
            hit_blocks: self.world.hit_blocks,
            hit_alpha: (self.world.hit_timer / 0.4).clamp(0.0, 1.0),
        }
    }
}

/// 无窗口演示脚本；Fire/Breach 会在爆炸后自动停在合适帧上以便截图。
pub fn simulate_script(game: &mut Game, script: Script) -> f32 {
    let dt = 1.0 / 60.0;
    let total = script.duration();
    let mut t = 0.0f32;
    let mut last_explosions = game.world.explosions;
    let mut last_boom_t = 0.0f32;
    while t < total - 1e-6 {
        let c = script.controls(t);
        game.step(dt, c);
        t += dt;
        let ex = game.world.explosions;
        if ex > last_explosions {
            last_explosions = ex;
            last_boom_t = t;
        }
        match script {
            Script::Fire => {
                if last_explosions >= 1 && t >= last_boom_t + 0.10 {
                    break;
                }
            }
            Script::Breach => {
                // 第三发爆炸后多等 1.5 秒：火光散尽，留下永久的大洞和满地碎砖
                if last_explosions >= 3 && t >= last_boom_t + 1.5 {
                    break;
                }
            }
            _ => {}
        }
    }
    game.now
}
