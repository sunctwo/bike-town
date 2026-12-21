//! 校园 + 可破坏建筑 + 坦克/炮弹/爆炸碎片。所有破坏都是持久的：alive 网格只减不增。

use crate::math::Vec3;
use std::f32::consts::PI;

pub const CELL: f32 = 1.2;
pub const CAMPUS_HALF: f32 = 49.0;
pub const SHELL_SPEED: f32 = 58.0;
pub const SHELL_RADIUS: f32 = 2.7;
pub const FIRE_COOLDOWN: f32 = 0.85;
pub const DEFAULT_SEED: u32 = 7;

// ---------- 建筑（格子化，可破坏） ----------
#[derive(Clone, Debug)]
pub struct Building {
    pub x0: f32,
    pub z0: f32,
    pub w: usize,
    pub d: usize,
    pub h: usize, // 墙体层数；屋顶在 y = h
    /// 每格初始类型：0 空，1 墙，2 玻璃窗，3 屋顶板
    pub kind: Vec<u8>,
    /// 当前是否还存在 —— 只会从 true 变成 false，永远不恢复
    pub alive: Vec<bool>,
    pub wall_color: u32,
    pub trim_color: u32,
    pub glass_color: u32,
    pub roof_color: u32,
    pub dirty: bool,
    pub initial_blocks: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct RemovedBlock {
    pub center: Vec3,
    pub half: Vec3,
    pub color: u32,
    pub kind: u8,
}

impl Building {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        x0: f32,
        z0: f32,
        w: usize,
        d: usize,
        h: usize,
        wall_color: u32,
        trim_color: u32,
        glass_color: u32,
        roof_color: u32,
    ) -> Self {
        let len = (h + 1) * d * w;
        let mut kind = vec![0u8; len];
        let idx = |x: usize, y: usize, z: usize| (y * d + z) * w + x;
        for y in 0..h {
            for z in 0..d {
                for x in 0..w {
                    let perimeter = x == 0 || x == w - 1 || z == 0 || z == d - 1;
                    if !perimeter {
                        continue;
                    }
                    let corner = (x == 0 || x == w - 1) && (z == 0 || z == d - 1);
                    // 正面（+Z）中间留 2 格宽门洞（只有底层）
                    let is_door = z == d - 1 && y == 0 && (x == w / 2 - 1 || x == w / 2);
                    if is_door {
                        continue;
                    }
                    // 规律窗户：1~2 层、隔格玻璃；转角保持实体墙
                    let is_window = !corner
                        && y >= 1
                        && y <= 2
                        && ((z == 0 || z == d - 1) && x % 2 == 1
                            || (x == 0 || x == w - 1) && z % 2 == 1);
                    kind[idx(x, y, z)] = if is_window { 2 } else { 1 };
                }
            }
        }
        // 屋顶板铺满最上层
        for z in 0..d {
            for x in 0..w {
                kind[idx(x, h, z)] = 3;
            }
        }
        let alive: Vec<bool> = kind.iter().map(|&k| k != 0).collect();
        let initial_blocks = alive.iter().filter(|&&a| a).count() as u32;
        Self {
            x0,
            z0,
            w,
            d,
            h,
            kind,
            alive,
            wall_color,
            trim_color,
            glass_color,
            roof_color,
            dirty: true,
            initial_blocks,
        }
    }

    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (y * self.d + z) * self.w + x
    }

    /// 格子在世界空间的盒子（中心 + 半边长）。墙板薄、屋顶板也薄，便于表现碎裂。
    pub fn block_box(&self, x: usize, y: usize, z: usize) -> (Vec3, Vec3) {
        if y == self.h {
            let c = Vec3::new(
                self.x0 + (x as f32 + 0.5) * CELL,
                self.h as f32 * CELL + 0.11,
                self.z0 + (z as f32 + 0.5) * CELL,
            );
            return (c, Vec3::new(CELL * 0.5 - 0.01, 0.11, CELL * 0.5 - 0.01));
        }
        let cx = self.x0 + (x as f32 + 0.5) * CELL;
        let cz = self.z0 + (z as f32 + 0.5) * CELL;
        let cy = (y as f32 + 0.5) * CELL;
        let on_x = x == 0 || x == self.w - 1;
        let on_z = z == 0 || z == self.d - 1;
        let (hx, hz) = if on_x && on_z {
            (0.18, 0.18)
        } else if on_x {
            (0.18, CELL * 0.5 - 0.015)
        } else {
            (CELL * 0.5 - 0.015, 0.18)
        };
        (
            Vec3::new(cx, cy, cz),
            Vec3::new(hx, CELL * 0.5 - 0.015, hz),
        )
    }

    pub fn color_of(&self, x: usize, y: usize, z: usize) -> u32 {
        match self.kind[self.idx(x, y, z)] {
            2 => self.glass_color,
            3 => self.roof_color,
            _ => {
                if y == 0 {
                    self.trim_color
                } else {
                    self.wall_color
                }
            }
        }
    }

    /// 世界坐标处是否被完整方块占据（炮弹用）。
    pub fn solid_at_point(&self, p: Vec3) -> bool {
        if p.x < self.x0
            || p.x >= self.x0 + self.w as f32 * CELL
            || p.z < self.z0
            || p.z >= self.z0 + self.d as f32 * CELL
            || p.y < 0.0
            || p.y >= (self.h + 1) as f32 * CELL
        {
            return false;
        }
        let x = ((p.x - self.x0) / CELL) as usize;
        let z = ((p.z - self.z0) / CELL) as usize;
        let y = (p.y / CELL).floor() as usize;
        if x >= self.w || z >= self.d || y > self.h {
            return false;
        }
        self.alive[self.idx(x, y, z)]
    }

    /// 球形爆炸：先清掉半径内的方块，再做「与地面连通」的支撑检查，悬空部分全部塌落。
    /// 返回所有消失方块的描述（用于生成碎片特效）。alive 只会被置为 false，永不恢复。
    pub fn blast(&mut self, pos: Vec3, radius: f32) -> Vec<RemovedBlock> {
        let mut removed: Vec<RemovedBlock> = Vec::new();
        // 建筑包围盒粗筛
        let min = Vec3::new(self.x0, 0.0, self.z0);
        let max = Vec3::new(
            self.x0 + self.w as f32 * CELL,
            (self.h + 1) as f32 * CELL,
            self.z0 + self.d as f32 * CELL,
        );
        let dx = (min.x - pos.x).max(0.0).max(pos.x - max.x);
        let dy = (min.y - pos.y).max(0.0).max(pos.y - max.y);
        let dz = (min.z - pos.z).max(0.0).max(pos.z - max.z);
        if dx * dx + dy * dy + dz * dz > radius * radius {
            return removed;
        }

        let w = self.w;
        let d = self.d;
        let h = self.h;
        let r2 = radius * radius;
        let mut any = false;
        for y in 0..=h {
            for z in 0..d {
                for x in 0..w {
                    let i = self.idx(x, y, z);
                    if !self.alive[i] {
                        continue;
                    }
                    let (c, half) = self.block_box(x, y, z);
                    let d2 = (c - pos).dot(c - pos);
                    if d2 < r2 {
                        self.alive[i] = false;
                        any = true;
                        removed.push(RemovedBlock {
                            center: c,
                            half,
                            color: self.color_of(x, y, z),
                            kind: self.kind[i],
                        });
                    }
                }
            }
        }

        // 支撑检查：从贴地(y=0)方块出发做 6 邻域 flood fill，未连通 => 悬空 => 塌落
        if any {
            let mut visited = vec![false; self.alive.len()];
            let mut queue: Vec<usize> = Vec::new();
            for z in 0..d {
                for x in 0..w {
                    let i = self.idx(x, 0, z);
                    if self.alive[i] && !visited[i] {
                        visited[i] = true;
                        queue.push(i);
                    }
                }
            }
            let mut head = 0;
            while head < queue.len() {
                let i = queue[head];
                head += 1;
                let x = i % w;
                let t = i / w;
                let z = t % d;
                let y = t / d;
                let mut try_push = |nx: usize, ny: usize, nz: usize, visited: &mut Vec<bool>| {
                    let ni = (ny * d + nz) * w + nx;
                    if self.alive[ni] && !visited[ni] {
                        visited[ni] = true;
                        queue.push(ni);
                    }
                };
                if x > 0 {
                    try_push(x - 1, y, z, &mut visited);
                }
                if x + 1 < w {
                    try_push(x + 1, y, z, &mut visited);
                }
                if z > 0 {
                    try_push(x, y, z - 1, &mut visited);
                }
                if z + 1 < d {
                    try_push(x, y, z + 1, &mut visited);
                }
                if y > 0 {
                    try_push(x, y - 1, z, &mut visited);
                }
                if y < h {
                    try_push(x, y + 1, z, &mut visited);
                }
            }
            for y in 0..=h {
                for z in 0..d {
                    for x in 0..w {
                        let i = self.idx(x, y, z);
                        if self.alive[i] && !visited[i] {
                            self.alive[i] = false;
                            let (c, half) = self.block_box(x, y, z);
                            removed.push(RemovedBlock {
                                center: c,
                                half,
                                color: self.color_of(x, y, z),
                                kind: self.kind[i],
                            });
                        }
                    }
                }
            }
        }
        if !removed.is_empty() {
            self.dirty = true;
        }
        removed
    }

}

// ---------- 场景道具 ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Tree,
    Lamp,
    Flagpole,
    Bench,
    Hoop,
}

#[derive(Clone, Copy, Debug)]
pub struct Prop {
    pub kind: PropKind,
    pub x: f32,
    pub z: f32,
    pub h: f32,
    pub rot: f32,
    pub r: f32,
}

// ---------- 坦克 ----------
#[derive(Clone, Copy, Debug)]
pub struct Tank {
    pub x: f32,
    pub z: f32,
    pub heading: f32, // 0 = 朝 -Z
    pub speed: f32,
    pub turret: f32, // 炮塔相对车体偏转
    pub cooldown: f32,
    pub recoil: f32,
    pub bump: f32,
}

impl Default for Tank {
    fn default() -> Self {
        Self {
            x: 0.0,
            z: 4.0,
            heading: 0.0,
            speed: 0.0,
            turret: 0.0,
            cooldown: 0.0,
            recoil: 0.0,
            bump: 0.0,
        }
    }
}

// ---------- 炮弹 ----------
#[derive(Clone, Copy, Debug)]
pub struct Shell {
    pub pos: Vec3,
    pub vel: Vec3,
    pub life: f32,
    pub trail_cd: f32,
    pub dead: bool,
}

// ---------- 粒子/碎片 ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    Fire,
    Smoke,
    Spark,
    Debris,
}

#[derive(Clone, Copy, Debug)]
pub struct Fx {
    pub kind: FxKind,
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub life: f32,
    pub size: f32, // Fire/Smoke 半径 / Spark 半径
    pub color: u32,
    pub rot: Vec3,     // Debris 旋转
    pub rot_vel: Vec3, // Debris 角速度
    pub half: Vec3,    // Debris 半尺寸
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Controls {
    pub throttle: f32, // W=+1 / S=-1
    pub steer: f32,    // D=+1 / A=-1
    pub turret: f32,   // E=+1 / Q=-1
    pub fire: bool,
}

// ---------- 世界 ----------
pub struct World {
    pub buildings: Vec<Building>,
    pub props: Vec<Prop>,
    pub tank: Tank,
    pub shells: Vec<Shell>,
    pub fx: Vec<Fx>,
    rng: u32,
    pub walls_broken: u32,
    pub total_blocks: u32,
    pub shells_fired: u32,
    pub explosions: u32,
    pub hit_blocks: u32,
    pub hit_timer: f32,
    pub shake: f32,
    pub shadow_dirty: bool,
}

struct LocalRng(u32);
impl LocalRng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn f(&mut self) -> f32 {
        (self.next() & 0xFFFF) as f32 / 65535.0
    }
    fn s(&mut self) -> f32 {
        self.f() * 2.0 - 1.0
    }
}

fn wrap_pi(a: f32) -> f32 {
    let mut x = a;
    while x > PI {
        x -= 2.0 * PI;
    }
    while x < -PI {
        x += 2.0 * PI;
    }
    x
}

impl World {
    pub fn new(seed: u32) -> Self {
        let seed = if seed == 0 { 0xACE1_2345 } else { seed };
        let buildings = vec![
            // 主教学楼（北侧，正对出生点）
            Building::new(-15.6, -26.0, 26, 7, 4, 0xf0e2c4, 0xb08a68, 0x9adce8, 0x5f7386),
            // 西侧教学楼
            Building::new(-45.6, -8.0, 16, 7, 3, 0xe8c6a6, 0x9c6a4c, 0x9adce8, 0x9a4a3a),
            // 东侧体育馆 / 礼堂
            Building::new(27.6, -8.0, 14, 7, 4, 0xc3d6e2, 0x6d8090, 0x9adce8, 0x4a5a78),
            // 西南图书馆
            Building::new(-44.4, 16.0, 12, 6, 3, 0xd8e4c2, 0x7c8b5e, 0x9adce8, 0x5e6b54),
        ];
        let total_blocks: u32 = buildings.iter().map(|b| b.initial_blocks).sum();

        let mut props = Vec::new();
        let tree = |x: f32, z: f32, h: f32| Prop {
            kind: PropKind::Tree,
            x,
            z,
            h,
            rot: 0.0,
            r: 0.65,
        };
        for (x, z, h) in [
            (-8.0, 12.0, 4.4),
            (8.0, 12.0, 4.0),
            (-8.0, 28.0, 4.8),
            (8.0, 28.0, 4.2),
            (-8.0, 42.0, 4.0),
            (8.0, 42.0, 4.6),
            (-18.0, -9.5, 4.5),
            (18.0, -9.5, 4.1),
            (-22.0, 6.0, 4.7),
            (-24.0, 12.0, 4.2),
            (-36.0, 10.0, 4.5),
            (-25.0, 30.0, 4.6),
            (-38.0, 34.0, 4.3),
            (-20.0, 40.0, 4.4),
            (11.5, 18.0, 4.2),
            (11.5, 34.0, 4.8),
            (20.0, 43.0, 4.5),
            (32.0, 44.0, 4.2),
            (45.0, 42.0, 4.6),
            (46.0, 10.0, 4.4),
            (34.0, 10.0, 4.1),
            (-30.0, 44.0, 4.3),
        ] {
            props.push(tree(x, z, h));
        }
        for (x, z) in [
            (-4.4, -14.0),
            (4.4, -14.0),
            (-4.4, -2.0),
            (4.4, -2.0),
            (-4.4, 14.0),
            (4.4, 14.0),
            (-4.4, 30.0),
            (4.4, 30.0),
            (-4.4, 44.0),
            (4.4, 44.0),
            (-20.0, 7.0),
            (20.0, 7.0),
        ] {
            props.push(Prop { kind: PropKind::Lamp, x, z, h: 4.8, rot: 0.0, r: 0.28 });
        }
        props.push(Prop { kind: PropKind::Flagpole, x: -7.0, z: -10.5, h: 8.6, rot: 0.0, r: 0.35 });
        props.push(Prop { kind: PropKind::Bench, x: 6.2, z: 20.0, h: 0.8, rot: 0.0, r: 0.9 });
        props.push(Prop { kind: PropKind::Bench, x: -6.2, z: 36.0, h: 0.8, rot: PI, r: 0.9 });
        props.push(Prop { kind: PropKind::Bench, x: 17.0, z: 39.0, h: 0.8, rot: PI, r: 0.9 });
        props.push(Prop { kind: PropKind::Hoop, x: 11.5, z: 26.0, h: 3.2, rot: 0.0, r: 0.4 });

        Self {
            buildings,
            props,
            tank: Tank::default(),
            shells: Vec::new(),
            fx: Vec::new(),
            rng: seed ^ 0x5EED_BEEF,
            walls_broken: 0,
            total_blocks,
            shells_fired: 0,
            explosions: 0,
            hit_blocks: 0,
            hit_timer: 0.0,
            shake: 0.0,
            shadow_dirty: false,
        }
    }

    /// 只重置坦克位置/速度/炮塔；建筑破坏状态永久保留！
    pub fn reset_tank(&mut self) {
        self.tank = Tank::default();
    }

    pub fn muzzle_pos(&self) -> (Vec3, Vec3) {
        let t = &self.tank;
        let a = t.heading + t.turret;
        let dir = Vec3::new(a.sin(), 0.0, -a.cos());
        let hf = Vec3::new(t.heading.sin(), 0.0, -t.heading.cos());
        // 炮塔转轴在车体中心偏后 0.15m，炮口距转轴 3.35m（后坐时缩回）
        let pivot_x = t.x - hf.x * 0.15;
        let pivot_z = t.z - hf.z * 0.15;
        let dist = 3.35 - t.recoil * 0.35;
        let pos = Vec3::new(pivot_x + dir.x * dist, 2.16, pivot_z + dir.z * dist);
        (pos, dir)
    }

    fn tank_blocked(&self, x: f32, z: f32, heading: f32) -> bool {
        let fwd = Vec3::new(heading.sin(), 0.0, -heading.cos());
        let right = Vec3::new(heading.cos(), 0.0, heading.sin());
        let samples = [
            (0.0, 0.0),
            (1.75, 0.0),
            (-1.75, 0.0),
            (1.65, 1.4),
            (1.65, -1.4),
            (-1.65, 1.4),
            (-1.65, -1.4),
            (0.0, 1.45),
            (0.0, -1.45),
        ];
        for (f, s) in samples {
            let px = x + fwd.x * f + right.x * s;
            let pz = z + fwd.z * f + right.z * s;
            for b in &self.buildings {
                if b.solid_at_point(Vec3::new(px, 0.6, pz))
                    || b.solid_at_point(Vec3::new(px, 1.8, pz))
                {
                    return true;
                }
            }
        }
        false
    }

    pub fn update(&mut self, dt: f32, c: Controls) {
        let dt = dt.clamp(0.0, 0.05);

        // ---------- 坦克移动 ----------
        {
            let mut t = self.tank;
            t.speed += c.throttle.clamp(-1.0, 1.0) * 11.0 * dt;
            t.speed -= t.speed * 1.6 * dt;
            t.speed = t.speed.clamp(-4.5, 8.0);
            let turn = c.steer.clamp(-1.0, 1.0) * (1.15 + 0.85 * (t.speed.abs() / 5.0).min(1.0));
            t.heading = wrap_pi(t.heading + turn * dt);
            t.turret = wrap_pi(t.turret + c.turret.clamp(-1.0, 1.0) * 1.9 * dt);
            t.cooldown = (t.cooldown - dt).max(0.0);
            t.recoil = (t.recoil - dt * 4.5).max(0.0);
            t.bump = (t.bump - dt * 3.0).max(0.0);

            let (sh, ch) = t.heading.sin_cos();
            let nx = t.x + sh * t.speed * dt;
            let nz = t.z - ch * t.speed * dt;
            let out = nx.abs() > CAMPUS_HALF || nz.abs() > CAMPUS_HALF;
            if !out && !self.tank_blocked(nx, nz, t.heading) {
                t.x = nx;
                t.z = nz;
            } else {
                t.speed *= -0.2;
                t.bump = 1.0;
            }
            self.tank = t;
        }

        // ---------- 坦克与道具碰撞（推出） ----------
        {
            let World { tank, props, .. } = self;
            for p in props.iter() {
                let dx = tank.x - p.x;
                let dz = tank.z - p.z;
                let min_d = 1.55 + p.r;
                let d2 = dx * dx + dz * dz;
                if d2 < min_d * min_d {
                    let d = d2.sqrt().max(0.001);
                    let push = min_d - d;
                    tank.x += dx / d * push;
                    tank.z += dz / d * push;
                    tank.speed *= 0.75;
                }
            }
        }

        // ---------- 开炮 ----------
        if c.fire && self.tank.cooldown <= 0.0 {
            let (muzzle, dir) = self.muzzle_pos();
            self.tank.cooldown = FIRE_COOLDOWN;
            self.tank.recoil = 1.0;
            self.shells_fired += 1;
            self.shells.push(Shell {
                pos: muzzle,
                vel: dir * SHELL_SPEED,
                life: 0.0,
                trail_cd: 0.0,
                dead: false,
            });
            self.shake = self.shake.max(0.55);
            self.spawn_muzzle_fx(muzzle, dir);
        }

        // ---------- 炮弹推进 + 命中检测 ----------
        let mut impacts: Vec<Vec3> = Vec::new();
        {
            let World { shells, buildings, props, fx, rng, .. } = self;
            for s in shells.iter_mut() {
                s.vel.y -= 6.0 * dt;
                s.pos = s.pos + s.vel * dt;
                s.life += dt;
                s.trail_cd -= dt;
                if s.trail_cd <= 0.0 {
                    s.trail_cd = 0.028;
                    *rng ^= *rng << 13;
                    *rng ^= *rng >> 17;
                    *rng ^= *rng << 5;
                    let jitter = ((*rng & 0xFF) as f32 / 255.0 - 0.5) * 0.12;
                    fx.push(Fx {
                        kind: FxKind::Smoke,
                        pos: s.pos + Vec3::new(jitter, jitter, jitter),
                        vel: Vec3::new(0.0, 0.35, 0.0),
                        age: 0.0,
                        life: 0.34,
                        size: 0.11,
                        color: 0xd8d2c4,
                        rot: Vec3::ZERO,
                        rot_vel: Vec3::ZERO,
                        half: Vec3::ZERO,
                    });
                }
                if s.pos.y <= 0.12 {
                    impacts.push(Vec3::new(s.pos.x, 0.22, s.pos.z));
                    s.dead = true;
                    continue;
                }
                if buildings.iter().any(|b| b.solid_at_point(s.pos)) {
                    impacts.push(s.pos);
                    s.dead = true;
                    continue;
                }
                if props.iter().any(|p| {
                    let dx = s.pos.x - p.x;
                    let dz = s.pos.z - p.z;
                    dx * dx + dz * dz < p.r * p.r && s.pos.y < p.h
                }) {
                    impacts.push(s.pos);
                    s.dead = true;
                    continue;
                }
                if s.life > 4.0 || s.pos.x.abs() > 62.0 || s.pos.z.abs() > 62.0 {
                    s.dead = true;
                }
            }
            shells.retain(|s| !s.dead);
        }
        for p in impacts {
            self.explode(p, SHELL_RADIUS);
        }

        // ---------- 粒子/碎片物理 ----------
        self.update_fx(dt);

        self.hit_timer = (self.hit_timer - dt).max(0.0);
        self.shake = (self.shake - dt * 2.2).max(0.0);
    }

    fn update_fx(&mut self, dt: f32) {
        let World { fx, .. } = self;
        for p in fx.iter_mut() {
            p.age += dt;
            match p.kind {
                FxKind::Fire => {
                    p.pos = p.pos + p.vel * dt;
                    p.vel = p.vel * (1.0 - 2.4 * dt).max(0.0);
                }
                FxKind::Smoke => {
                    p.pos = p.pos + p.vel * dt;
                    p.vel = p.vel * (1.0 - 0.9 * dt).max(0.0);
                    p.vel.y += 0.5 * dt;
                }
                FxKind::Spark => {
                    p.vel.y -= 18.0 * dt;
                    p.pos = p.pos + p.vel * dt;
                    if p.pos.y < 0.05 {
                        p.pos.y = 0.05;
                        p.vel.y = -p.vel.y * 0.4;
                        p.vel.x *= 0.6;
                        p.vel.z *= 0.6;
                    }
                }
                FxKind::Debris => {
                    p.vel.y -= 20.0 * dt;
                    p.pos = p.pos + p.vel * dt;
                    p.rot = p.rot + p.rot_vel * dt;
                    let floor = p.half.y * 0.55;
                    if p.pos.y < floor {
                        p.pos.y = floor;
                        if p.vel.y < -0.8 {
                            p.vel.y = -p.vel.y * 0.35;
                            p.vel.x *= 0.68;
                            p.vel.z *= 0.68;
                            p.rot_vel = p.rot_vel * 0.7;
                        } else {
                            p.vel.y = 0.0;
                            p.vel.x *= 0.8;
                            p.vel.z *= 0.8;
                            p.rot_vel = p.rot_vel * 0.8;
                        }
                    }
                }
            }
        }
        fx.retain(|p| p.age < p.life);
        // 粒子上限，避免长时间开炮卡顿
        const MAX_FX: usize = 520;
        if fx.len() > MAX_FX {
            let drop = fx.len() - MAX_FX;
            fx.drain(0..drop);
        }
    }

    fn explode(&mut self, pos: Vec3, radius: f32) {
        self.explosions += 1;
        let mut removed: Vec<RemovedBlock> = Vec::new();
        for b in &mut self.buildings {
            removed.extend(b.blast(pos, radius));
        }
        let broken = removed.len() as u32;
        if broken > 0 {
            self.walls_broken += broken;
            self.hit_blocks = broken;
            self.hit_timer = 1.6;
            self.shadow_dirty = true;
        }
        self.shake = self.shake.max(1.0);
        self.spawn_explosion_fx(pos, &removed);
    }

    fn spawn_explosion_fx(&mut self, pos: Vec3, removed: &[RemovedBlock]) {
        let mut rng = LocalRng(self.rng);
        let zero = Vec3::ZERO;

        // 火球
        for _ in 0..8 {
            let off = Vec3::new(rng.s() * 0.8, rng.s() * 0.55 + 0.15, rng.s() * 0.8);
            let vel = Vec3::new(rng.s() * 2.4, rng.f() * 2.2 + 0.4, rng.s() * 2.4);
            let life = 0.40 + rng.f() * 0.26;
            let size = 0.85 + rng.f() * 0.65;
            self.fx.push(Fx {
                kind: FxKind::Fire,
                pos: pos + off,
                vel,
                age: 0.0,
                life,
                size,
                color: 0xffcc66,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        // 烟（保持小团、短寿命，别挡住炸开的墙洞）
        for _ in 0..7 {
            let off = Vec3::new(rng.s() * 0.8, rng.f() * 0.55, rng.s() * 0.8);
            let vel = Vec3::new(rng.s() * 1.8, 1.2 + rng.f() * 2.4, rng.s() * 1.8);
            let life = 0.45 + rng.f() * 0.40;
            let size = 0.42 + rng.f() * 0.30;
            self.fx.push(Fx {
                kind: FxKind::Smoke,
                pos: pos + off,
                vel,
                age: 0.0,
                life,
                size,
                color: 0x6a6a6a,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        // 火星
        for _ in 0..22 {
            let a = rng.f() * 2.0 * PI;
            let up = rng.f();
            let speed = 7.0 + rng.f() * 11.0;
            let vel = Vec3::new(
                a.cos() * speed * (1.0 - up * 0.5),
                up * 9.0 + 2.0,
                a.sin() * speed * (1.0 - up * 0.5),
            );
            let p = pos + Vec3::new(rng.s() * 0.3, rng.f() * 0.3, rng.s() * 0.3);
            let life = 0.45 + rng.f() * 0.5;
            let size = 0.05 + rng.f() * 0.06;
            self.fx.push(Fx {
                kind: FxKind::Spark,
                pos: p,
                vel,
                age: 0.0,
                life,
                size,
                color: 0xffe08a,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        // 墙体碎片：每个消失方块崩成 2 块飞散碎片（数量有上限防止爆卡）
        let budget = if self.fx.len() > 350 { 30 } else { 100 };
        for (ri, rb) in removed.iter().enumerate() {
            if ri >= budget {
                break;
            }
            for _ in 0..2 {
                if self.fx.len() > 510 {
                    break;
                }
                let dir = (rb.center - pos).normalize();
                let speed = 2.5 + rng.f() * 6.5;
                let vel = Vec3::new(
                    dir.x * speed + rng.s() * 3.0,
                    2.0 + rng.f() * 6.5,
                    dir.z * speed + rng.s() * 3.0,
                );
                let (half, color) = match rb.kind {
                    3 => (
                        Vec3::new(
                            0.22 + rng.f() * 0.18,
                            0.07 + rng.f() * 0.04,
                            0.22 + rng.f() * 0.18,
                        ),
                        rb.color,
                    ),
                    2 => (
                        Vec3::new(0.14 + rng.f() * 0.12, 0.18 + rng.f() * 0.12, 0.05),
                        0x9adce8,
                    ),
                    _ => (
                        Vec3::new(
                            (rb.half.x * 0.7).clamp(0.1, 0.28),
                            (rb.half.y * 0.7).clamp(0.08, 0.28),
                            (rb.half.z * 0.7).clamp(0.1, 0.28),
                        ),
                        rb.color,
                    ),
                };
                let p = rb.center + Vec3::new(rng.s() * 0.25, rng.s() * 0.25, rng.s() * 0.25);
                let life = 5.0 + rng.f() * 5.0;
                let rot = Vec3::new(rng.f() * 3.0, rng.f() * 3.0, rng.f() * 3.0);
                let rot_vel = Vec3::new(rng.s() * 7.0, rng.s() * 7.0, rng.s() * 7.0);
                self.fx.push(Fx {
                    kind: FxKind::Debris,
                    pos: p,
                    vel,
                    age: 0.0,
                    life,
                    size: 0.0,
                    color,
                    rot,
                    rot_vel,
                    half,
                });
            }
        }
        self.rng = rng.0;
    }

    fn spawn_muzzle_fx(&mut self, muzzle: Vec3, dir: Vec3) {
        let mut rng = LocalRng(self.rng);
        let zero = Vec3::ZERO;
        for _ in 0..2 {
            let p = muzzle + dir * 0.25 + Vec3::new(rng.s() * 0.1, rng.s() * 0.1, rng.s() * 0.1);
            let vel = dir * (3.0 + rng.f() * 2.0);
            let life = 0.14 + rng.f() * 0.08;
            let size = 0.36 + rng.f() * 0.16;
            self.fx.push(Fx {
                kind: FxKind::Fire,
                pos: p,
                vel,
                age: 0.0,
                life,
                size,
                color: 0xffdd88,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        for _ in 0..3 {
            let vel = dir * (1.5 + rng.f()) + Vec3::new(0.0, 0.8, 0.0);
            let life = 0.5 + rng.f() * 0.4;
            self.fx.push(Fx {
                kind: FxKind::Smoke,
                pos: muzzle + dir * 0.5,
                vel,
                age: 0.0,
                life,
                size: 0.22,
                color: 0xbfb9ad,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        for _ in 0..5 {
            let vel = dir * (9.0 + rng.f() * 8.0)
                + Vec3::new(rng.s() * 3.0, rng.f() * 3.0, rng.s() * 3.0);
            let life = 0.25 + rng.f() * 0.25;
            self.fx.push(Fx {
                kind: FxKind::Spark,
                pos: muzzle,
                vel,
                age: 0.0,
                life,
                size: 0.05,
                color: 0xffe08a,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        self.rng = rng.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campus_layout() {
        let w = World::new(DEFAULT_SEED);
        assert_eq!(w.buildings.len(), 4);
        assert!(w.total_blocks > 600, "total blocks = {}", w.total_blocks);
        assert!(w.props.iter().filter(|p| p.kind == PropKind::Tree).count() >= 15);
        assert!(w.props.iter().any(|p| p.kind == PropKind::Flagpole));
        assert!(!w.buildings[0].solid_at_point(Vec3::new(0.0, 0.6, -20.0))); // 门洞
        assert!(w.buildings[0].solid_at_point(Vec3::new(0.0, 1.8, -18.2))); // 门上方墙体/玻璃
        let a = World::new(DEFAULT_SEED);
        let b = World::new(DEFAULT_SEED);
        assert_eq!(a.total_blocks, b.total_blocks);
        for (ba, bb) in a.buildings.iter().zip(b.buildings.iter()) {
            assert_eq!(ba.alive, bb.alive);
        }
    }

    #[test]
    fn blast_destroys_wall_and_never_repairs() {
        let mut w = World::new(DEFAULT_SEED);
        // 主教学楼正面墙中心附近
        let hit = Vec3::new(0.0, 1.8, -18.2);
        let removed = w.buildings[0].blast(hit, SHELL_RADIUS);
        assert!(!removed.is_empty());
        let broken = removed.len() as u32;
        w.walls_broken += broken;
        assert!(w.walls_broken > 5, "broken = {}", w.walls_broken);
        let blocks_after = w.buildings[0].alive.iter().filter(|&&a| a).count();
        assert!(blocks_after < w.buildings[0].initial_blocks as usize);

        // 再炸同一位置：已经碎掉的格子不会再被计算
        let before = w.walls_broken;
        let removed2 = w.buildings[0].blast(hit, SHELL_RADIUS);
        w.walls_broken += removed2.len() as u32;
        assert!(removed2.len() < removed.len());
        assert!(w.walls_broken >= before);

        // R 重置坦克后，墙仍然是碎的
        let snapshot: Vec<bool> = w.buildings[0].alive.clone();
        w.reset_tank();
        assert_eq!(w.buildings[0].alive, snapshot);
        assert_eq!(w.walls_broken, broken + removed2.len() as u32);
        assert!(w.buildings[0].alive.iter().any(|&a| !a));
    }

    #[test]
    fn tank_can_fire_and_breach_building() {
        let mut w = World::new(DEFAULT_SEED);
        let c = Controls { fire: true, ..Default::default() };
        let mut fired_frames = 0;
        for _ in 0..90 {
            w.update(1.0 / 60.0, c);
            if w.shells_fired > 0 {
                fired_frames += 1;
            }
            if w.walls_broken > 0 {
                break;
            }
        }
        assert_eq!(w.shells_fired, 1, "cooldown should allow only 1 shot");
        assert!(fired_frames > 0);
        assert!(w.walls_broken > 0, "shell should destroy wall blocks");
        assert!(w.shadow_dirty);
        // 碎片存在
        assert!(w.fx.iter().any(|p| p.kind == FxKind::Debris));
        assert!(w.fx.iter().any(|p| p.kind == FxKind::Fire));
    }

    #[test]
    fn tank_drives_and_is_blocked_by_wall() {
        let mut w = World::new(DEFAULT_SEED);
        let c = Controls { throttle: 1.0, ..Default::default() };
        let z0 = w.tank.z;
        for _ in 0..45 {
            w.update(1.0 / 60.0, c);
        }
        assert!(w.tank.z < z0 - 1.5, "should move north: z={}", w.tank.z);
        assert!(w.tank.speed > 3.0, "speed={}", w.tank.speed);
        // 一直开：会被主教学楼挡住，不会穿墙
        for _ in 0..600 {
            w.update(1.0 / 60.0, c);
        }
        let wall_z = -17.6;
        assert!(w.tank.z > wall_z - 0.1, "tank z={} passed wall front {}", w.tank.z, wall_z);
    }

    #[test]
    fn blast_creates_permanent_hole_and_tank_can_drive_through() {
        let mut w = World::new(DEFAULT_SEED);
        // 在主楼开一个足够大的洞（连续炸几次）
        let mut removed_total = 0u32;
        for k in 0..6 {
            let x = -2.4 + k as f32 * 1.0;
            let r = w.buildings[0].blast(Vec3::new(x, 1.5, -18.2), 2.6);
            removed_total += r.len() as u32;
        }
        assert!(removed_total > 20);
        // 洞中心已经不再阻挡坦克
        assert!(!w.tank_blocked(0.0, -18.2, 0.0));
    }

    #[test]
    fn explosion_fx_expire_and_walls_stay_broken() {
        let mut w = World::new(DEFAULT_SEED);
        w.explode(Vec3::new(0.0, 1.8, -18.2), SHELL_RADIUS);
        let broken = w.walls_broken;
        assert!(broken > 0);
        assert!(!w.fx.is_empty());
        // 推进 12 秒（不重置）：临时粒子消失，但墙的缺口永久保留
        for _ in 0..720 {
            w.update(1.0 / 60.0, Controls::default());
        }
        assert!(w.fx.len() < 20, "temporary fx should mostly expire: {}", w.fx.len());
        assert_eq!(w.walls_broken, broken);
        assert!(w.buildings[0].alive.iter().any(|&a| !a));
    }
}
