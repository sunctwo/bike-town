//! 游戏状态：多机位相机（追尾 / 炮瞄 / 环绕）、HUD 数据、任务进度、演示脚本（无窗口截图/基准用）。

use crate::math::Vec3;
use crate::objectives::Objectives;
use crate::render::{Camera, HudState, MinimapData, MinimapRect};
use crate::scene::noise1;
use crate::world::{Controls, ShellKind, World, CELL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CamMode {
    Chase,
    Gunner,
    Orbit,
}

impl CamMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chase => "CHASE",
            Self::Gunner => "GUNNER",
            Self::Orbit => "ORBIT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Spawn,
    Drive,
    Fire,
    Breach,
    Ap,
    Smash,
    Tour,
}

impl Script {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "spawn" => Some(Self::Spawn),
            "drive" => Some(Self::Drive),
            "fire" | "boom" => Some(Self::Fire),
            "breach" | "destroy" => Some(Self::Breach),
            "ap" | "pierce" => Some(Self::Ap),
            "smash" | "props" => Some(Self::Smash),
            "tour" | "wide" => Some(Self::Tour),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Drive => "drive",
            Self::Fire => "fire",
            Self::Breach => "breach",
            Self::Ap => "ap",
            Self::Smash => "smash",
            Self::Tour => "tour",
        }
    }
    pub fn duration(self) -> f32 {
        match self {
            Self::Spawn => 0.5,
            Self::Drive => 2.4,
            Self::Fire => 4.0,
            Self::Breach => 6.0,
            Self::Ap => 4.0,
            Self::Smash => 5.0,
            Self::Tour => 1.2,
        }
    }
    pub fn controls(self, t: f32) -> Controls {
        match self {
            Self::Spawn | Self::Tour => Controls::default(),
            Self::Drive => Controls { throttle: 1.0, ..Default::default() },
            Self::Fire => Controls { fire: t >= 0.25, ..Default::default() },
            Self::Breach => {
                let fire = (0.25..0.32).contains(&t)
                    || (1.15..1.22).contains(&t)
                    || (2.05..2.12).contains(&t)
                    || (2.95..3.02).contains(&t);
                let turret = if (0.80..0.90).contains(&t) {
                    1.0
                } else if (1.65..1.85).contains(&t) {
                    -1.0
                } else {
                    0.0
                };
                Controls { fire, turret, ..Default::default() }
            }
            Self::Ap => {
                let fire = (0.25..0.32).contains(&t) || (1.45..1.52).contains(&t);
                Controls { fire, ..Default::default() }
            }
            Self::Smash => {
                let throttle = if t > 0.2 { 1.0 } else { 0.0 };
                Controls { throttle, ..Default::default() }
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
    pub cam_mode: CamMode,
    pub minimap_on: bool,
    pub paused: bool,
    pub tour_shot: bool,
    objective: Objectives,
    toast: String,
    toast_timer: f32,
    toast_all: bool,
    orbit_angle: f32,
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
            help_timer: 9.0,
            help_alpha: 1.0,
            cam_mode: CamMode::Chase,
            minimap_on: true,
            paused: false,
            tour_shot: false,
            objective: Objectives::new(),
            toast: String::new(),
            toast_timer: 0.0,
            toast_all: false,
            orbit_angle: 0.6,
        };
        g.objective.sync(&g.world, 0.0);
        g.snap_camera();
        g
    }

    /// 只重置坦克；被炸碎的墙、倒下的树、烧毁的车、焦痕、瓦砾全部保留。
    pub fn reset(&mut self) {
        self.world.reset_tank();
        self.snap_camera();
    }

    pub fn cycle_camera(&mut self) {
        self.cam_mode = match self.cam_mode {
            CamMode::Chase => CamMode::Gunner,
            CamMode::Gunner => CamMode::Orbit,
            CamMode::Orbit => CamMode::Chase,
        };
        self.tour_shot = false;
    }

    pub fn toggle_minimap(&mut self) {
        self.minimap_on = !self.minimap_on;
    }

    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
    }

    pub fn set_shell(&mut self, k: ShellKind) {
        self.world.set_shell(k);
    }

    pub fn cycle_shell(&mut self) {
        self.world.cycle_shell();
    }

    fn chase_targets(t: &crate::world::Tank) -> (Vec3, Vec3) {
        let (sh, ch) = t.heading.sin_cos();
        let back = 9.8 + t.speed * 0.24;
        let hgt = 4.6 + t.speed * 0.06;
        let lateral = 2.2f32;
        // right = (cos h, sin h)
        let eye = Vec3::new(
            t.x + sh * back + ch * lateral,
            hgt,
            t.z + ch * back + sh * lateral,
        );
        let look = Vec3::new(
            t.x + sh * 3.4 + ch * 0.5,
            1.75,
            t.z - ch * 3.4 + sh * 0.5,
        );
        (eye, look)
    }

    fn snap_camera(&mut self) {
        let t = &self.world.tank;
        let (eye, look) = Self::chase_targets(t);
        self.cam_pos = eye;
        self.cam_look = look;
        self.fov = 60.0 + t.speed.abs() * 0.5;
    }

    pub fn step(&mut self, dt: f32, controls: Controls) {
        let dt = dt.clamp(0.0, 0.05);
        self.now += dt;

        // 帮助卡：有操作就淡出，9 秒自动消失
        let active = controls.throttle.abs() > 0.01
            || controls.steer.abs() > 0.01
            || controls.turret.abs() > 0.01
            || controls.fire
            || controls.mg;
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

        // 任务进度同步 + 完成提示
        self.objective.sync(&self.world, self.now);
        if !self.objective.newly_done.is_empty() {
            if self.objective.all_done() {
                self.toast = "CAMPUS DEMOLISHED - ALL OBJECTIVES COMPLETE".to_string();
                self.toast_timer = 4.5;
                self.toast_all = true;
            } else {
                let i = self.objective.newly_done[0];
                let o = &self.objective.list[i];
                self.toast = format!("OBJECTIVE COMPLETE +{}", o.points);
                self.toast_timer = 2.6;
                self.toast_all = false;
            }
        }
        self.toast_timer = (self.toast_timer - dt).max(0.0);

        // 相机
        match self.cam_mode {
            CamMode::Chase => {
                let t = &self.world.tank;
                let (desired, look_t) = Self::chase_targets(t);
                let a = 1.0 - (-dt * 4.2).exp();
                self.cam_pos = self.cam_pos.lerp(desired, a);
                let b = 1.0 - (-dt * 6.0).exp();
                self.cam_look = self.cam_look.lerp(look_t, b);
                let fov_t = 60.0 + t.speed.abs() * 0.5;
                self.fov += (fov_t - self.fov) * (dt * 4.0).min(1.0);
            }
            CamMode::Gunner => {
                self.fov = 26.0;
                self.orbit_angle = 0.0;
            }
            CamMode::Orbit => {
                self.orbit_angle += dt * if self.tour_shot { 0.04 } else { 0.28 };
                self.fov = 58.0;
            }
        }
    }

    pub fn view(&self, aspect: f32) -> Camera {
        let t = &self.world.tank;
        let sh = self.world.shake;
        let shake_amt = if self.tour_shot { 0.0 } else { sh };
        match self.cam_mode {
            CamMode::Chase => {
                let mut eye = self.cam_pos;
                if shake_amt > 0.01 {
                    eye.x += noise1(self.now * 9.0 + 0.3) * shake_amt * 0.22;
                    eye.y += noise1(self.now * 7.0 + 2.1) * shake_amt * 0.16;
                    eye.z += noise1(self.now * 8.0 + 4.7) * shake_amt * 0.10;
                }
                Camera::look_at(eye, self.cam_look, self.fov.clamp(40.0, 100.0), aspect)
            }
            CamMode::Gunner => {
                let a = t.heading + t.turret;
                let dir = Vec3::new(a.sin(), 0.0, -a.cos());
                let eye = Vec3::new(
                    t.x + dir.x * 1.15 + noise1(self.now * 11.0) * shake_amt * 0.05,
                    2.78 + noise1(self.now * 8.0) * shake_amt * 0.04,
                    t.z + dir.z * 1.15,
                );
                let look = eye + dir * 50.0 + Vec3::new(0.0, -1.25, 0.0);
                Camera::look_at(eye, look, 26.0, aspect)
            }
            CamMode::Orbit => {
                if self.tour_shot {
                    // 校园全景航拍：俯瞰主楼、钟楼、田径场与整个校区
                    let center = Vec3::new(0.0, 3.0, -4.0);
                    let ang = 2.25 + self.now * 0.03;
                    let r = 64.0;
                    let eye = Vec3::new(center.x + ang.cos() * r, 33.0, center.z + ang.sin() * r);
                    Camera::look_at(eye, center, 56.0, aspect)
                } else {
                    let ang = self.orbit_angle;
                    let look = Vec3::new(t.x, 1.6, t.z);
                    let eye = Vec3::new(
                        t.x + ang.cos() * 17.0,
                        9.0 + (ang * 0.7).sin() * 1.8,
                        t.z + ang.sin() * 17.0,
                    );
                    Camera::look_at(eye, look, 58.0, aspect)
                }
            }
        }
    }

    pub fn hud(&self) -> HudState {
        let t = &self.world.tank;
        let cur = self.objective.current();
        let (title, hint, prog, target, idx) = match cur {
            Some(i) => {
                let o = &self.objective.list[i];
                (o.title.to_string(), o.hint.to_string(), o.progress, o.target, i)
            }
            None => (String::new(), String::new(), 1, 1, self.objective.list.len()),
        };
        let minimap = if self.minimap_on {
            let rects = self
                .world
                .buildings
                .iter()
                .map(|b| {
                    let alive = b.alive.iter().filter(|&&a| a).count() as f32;
                    let intact = alive / b.initial_blocks.max(1) as f32;
                    MinimapRect {
                        x0: b.x0,
                        z0: b.z0,
                        x1: b.x0 + b.w as f32 * CELL,
                        z1: b.z0 + b.d as f32 * CELL,
                        intact,
                    }
                })
                .collect();
            let props = self
                .world
                .props
                .iter()
                .filter(|p| p.alive)
                .map(|p| (p.x, p.z))
                .collect();
            let vehicles = self
                .world
                .vehicles
                .iter()
                .map(|v| (v.x, v.z, v.alive))
                .collect();
            Some(MinimapData {
                rects,
                props,
                vehicles,
                tank_x: t.x,
                tank_z: t.z,
                heading: t.heading,
                turret: t.turret,
            })
        } else {
            None
        };
        let toast_alpha = if self.toast_timer > 0.0 {
            // 末尾 0.5 秒淡出
            (self.toast_timer / 0.5).clamp(0.0, 1.0).min((4.5 - self.toast_timer) / 0.15 + 0.2)
        } else {
            0.0
        };
        HudState {
            speed_kmh: (t.speed.abs() * 3.6).round() as u32,
            shells: self.world.shells_fired,
            walls_broken: self.world.walls_broken,
            cooldown: t.cooldown,
            help_alpha: self.help_alpha,
            hit_blocks: self.world.hit_blocks,
            hit_alpha: (self.world.hit_timer / 0.4).clamp(0.0, 1.0),
            camera_label: if self.cam_mode == CamMode::Orbit && self.tour_shot {
                "TOUR"
            } else {
                self.cam_mode.label()
            },
            gunner: self.cam_mode == CamMode::Gunner && !self.tour_shot,
            shell_label: t.shell.label(),
            shell_ap: t.shell == ShellKind::Ap,
            mg_cd: t.mg_cd,
            minimap_on: self.minimap_on,
            paused: self.paused,
            objective_title: title,
            objective_hint: hint,
            objective_progress: prog,
            objective_target: target,
            objective_index: idx,
            objective_count: self.objective.list.len(),
            score: self.objective.score,
            done_count: self.objective.done_count(),
            toast: self.toast.clone(),
            toast_alpha,
            all_done: self.objective.all_done(),
            props_destroyed: self.world.props_destroyed,
            vehicles_destroyed: self.world.vehicles_destroyed,
            ap_pierces: self.world.ap_pierces,
            minimap,
        }
    }
}

/// 无窗口演示脚本；会在合适帧停下以便截图。
pub fn simulate_script(game: &mut Game, script: Script) -> f32 {
    let dt = 1.0 / 60.0;
    let total = script.duration();
    let mut t = 0.0f32;
    let mut last_explosions = game.world.explosions;
    let mut last_boom_t = 0.0f32;

    match script {
        Script::Ap => {
            game.world.set_shell(ShellKind::Ap);
            game.world.tank.x = 0.0;
            game.world.tank.z = -8.0;
            game.world.tank.heading = 0.0;
            game.world.tank.turret = 0.0;
            game.minimap_on = false;
        }
        Script::Smash => {
            // 从主路侧面穿过林荫道，撞倒树和路灯
            game.world.tank.x = -8.0;
            game.world.tank.z = 24.0;
            game.world.tank.heading = 0.0;
        }
        Script::Tour => {
            game.cam_mode = CamMode::Orbit;
            game.tour_shot = true;
            game.minimap_on = true;
            game.help_alpha = 0.0;
        }
        _ => {}
    }

    if script != Script::Spawn {
        game.help_alpha = 0.0;
        game.help_timer = 0.0;
    }

    // 脚本从出生点出发；重新对齐相机避免瞬移后还在旧位置
    if matches!(script, Script::Ap | Script::Smash | Script::Tour) {
        let (e, l) = Game::chase_targets(&game.world.tank);
        game.cam_pos = e;
        game.cam_look = l;
    } else {
        game.snap_camera();
    }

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
                if last_explosions >= 3 && t >= last_boom_t + 1.2 {
                    break;
                }
            }
            Script::Ap => {
                if game.world.ap_pierces >= 2 && t >= 1.0 {
                    break;
                }
            }
            Script::Smash => {
                if game.world.props_destroyed >= 1 && t > 1.5 {
                    break;
                }
            }
            _ => {}
        }
    }
    game.now
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::DEFAULT_SEED;

    #[test]
    fn camera_modes_and_views_switch() {
        let mut g = Game::new(DEFAULT_SEED);
        assert_eq!(g.cam_mode, CamMode::Chase);
        let aspect = 1024.0 / 640.0;
        let chase = g.view(aspect);
        assert!(chase.forward.z < -0.5);
        g.cycle_camera();
        assert_eq!(g.cam_mode, CamMode::Gunner);
        g.step(1.0 / 60.0, Controls::default());
        let gunner = g.view(aspect);
        assert!((gunner.tan_half - 26.0f32.to_radians().tan() * 0.5).abs() < 0.08);
        assert!(gunner.eye.y > 2.5);
        assert_eq!(g.hud().camera_label, "GUNNER");
        assert!(g.hud().gunner);
        g.cycle_camera();
        assert_eq!(g.cam_mode, CamMode::Orbit);
        g.step(1.0 / 60.0, Controls::default());
        let orbit = g.view(aspect);
        assert!(orbit.eye.y > 5.0);
        g.tour_shot = true;
        let tour = g.view(aspect);
        assert!(tour.eye.y > 25.0);
        g.cycle_camera();
        assert_eq!(g.cam_mode, CamMode::Chase);
        assert!(!g.tour_shot);
        let mm = g.minimap_on;
        g.toggle_minimap();
        assert_eq!(g.minimap_on, !mm);
        g.toggle_pause();
        assert!(g.paused);
        g.toggle_pause();
        assert!(!g.paused);
    }

    #[test]
    fn scripts_showcase_features() {
        let mut g = Game::new(DEFAULT_SEED);
        simulate_script(&mut g, Script::Ap);
        assert!(g.world.ap_pierces >= 2, "ap = {}", g.world.ap_pierces);
        let broken = g.world.walls_broken;
        g.reset();
        assert_eq!(g.world.walls_broken, broken, "reset must not repair walls");

        let mut g = Game::new(DEFAULT_SEED);
        simulate_script(&mut g, Script::Smash);
        assert!(g.world.props_destroyed >= 1);
        assert!(g.world.decals.iter().any(|&d| d >= 128), "tank should leave tread marks");

        let mut g = Game::new(DEFAULT_SEED);
        simulate_script(&mut g, Script::Tour);
        assert_eq!(g.cam_mode, CamMode::Orbit);
        assert!(g.tour_shot);
        assert_eq!(g.hud().camera_label, "TOUR");

        let mut g = Game::new(DEFAULT_SEED);
        simulate_script(&mut g, Script::Fire);
        let hud = g.hud();
        assert!(g.world.walls_broken > 0);
        assert_eq!(hud.objective_title, "BREACH MAIN HALL");
        assert!(hud.objective_progress > 0);
        assert!(hud.minimap.is_some());
    }
}
