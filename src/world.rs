//! 校园 + 可破坏建筑 + 坦克/炮弹/爆炸碎片。所有破坏都是持久的：alive 网格只减不增。

use crate::math::Vec3;
use std::f32::consts::{FRAC_PI_2, PI};

pub const CELL: f32 = 1.2;
pub const CAMPUS_HALF: f32 = 70.0;
pub const SHELL_SPEED: f32 = 58.0;
pub const SHELL_RADIUS: f32 = 2.7;
pub const AP_SPEED: f32 = 84.0;
pub const AP_RADIUS: f32 = 1.35;
pub const MG_SPEED: f32 = 96.0;
pub const MG_RADIUS: f32 = 0.62;
pub const MG_COOLDOWN: f32 = 0.085;
pub const FIRE_COOLDOWN: f32 = 0.85;
pub const DEFAULT_SEED: u32 = 7;
/// 地面贴花（焦痕/履带印）世界范围与分辨率：永久保留，R 重置也不会消失。
pub const DECAL_HALF: f32 = 74.0;
pub const DECAL_N: usize = 256;
pub const RUBBLE_MAX: usize = 520;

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
    /// 被坦克撞倒或被炮弹炸毁后永久消失（不会重生）
    pub alive: bool,
}

// ---------- 车辆（可被炸毁 / 撞毁，残骸持续冒烟） ----------
#[derive(Clone, Copy, Debug)]
pub struct Vehicle {
    pub x: f32,
    pub z: f32,
    pub heading: f32,
    pub bus: bool, // true = 校车，false = 小汽车
    pub alive: bool,
    pub burn: f32, // 残骸余烬时间，持续冒烟
}

// ---------- 永久瓦砾堆 / 烟源 ----------
#[derive(Clone, Copy, Debug)]
pub struct RubblePiece {
    pub pos: Vec3,
    pub half: Vec3,
    pub color: u32,
    pub yaw: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    pub pos: Vec3,
    pub life: f32,
    pub timer: f32,
    pub hot: bool, // true = 带火苗的燃烧残骸
}

// ---------- 坦克 ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    He,
    Ap,
    Mg,
}

impl ShellKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::He => "HE",
            Self::Ap => "AP",
            Self::Mg => "MG",
        }
    }
}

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
    pub shell: ShellKind,
    pub mg_cd: f32,
    pub track_cd: f32,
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
            shell: ShellKind::He,
            mg_cd: 0.0,
            track_cd: 0.0,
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
    pub kind: ShellKind,
    /// AP 穿甲弹剩余穿透次数
    pub pierce: u8,
    pub mg: bool,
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
    pub fire: bool,    // 主炮（HE / AP）
    pub mg: bool,      // 车载机枪连射
}

// ---------- 世界 ----------
pub struct World {
    pub buildings: Vec<Building>,
    pub props: Vec<Prop>,
    pub vehicles: Vec<Vehicle>,
    pub tank: Tank,
    pub shells: Vec<Shell>,
    pub fx: Vec<Fx>,
    pub rubble: Vec<RubblePiece>,
    pub emitters: Vec<Emitter>,
    /// 永久地面贴花：0 无 / 1 焦痕 / 2 履带印（按强度叠加），范围 ±DECAL_HALF
    pub decals: Vec<u8>,
    rng: u32,
    pub walls_broken: u32,
    pub total_blocks: u32,
    pub shells_fired: u32,
    pub explosions: u32,
    pub hit_blocks: u32,
    pub hit_timer: f32,
    pub shake: f32,
    pub shadow_dirty: bool,
    pub props_dirty: bool,
    pub vehicles_dirty: bool,
    pub rubble_dirty: bool,
    pub building_damage: Vec<u32>,
    pub props_destroyed: u32,
    pub vehicles_destroyed: u32,
    pub ap_pierces: u32,
    pub mg_fired: u32,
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
            // 0 主教学楼（北侧，正对出生点）
            Building::new(-15.6, -26.0, 26, 7, 4, 0xf0e2c4, 0xb08a68, 0x9adce8, 0x5f7386),
            // 1 西侧实验楼
            Building::new(-45.6, -8.0, 16, 7, 4, 0xe8c6a6, 0x9c6a4c, 0x9adce8, 0x9a4a3a),
            // 2 东侧体育馆 / 礼堂
            Building::new(27.6, -8.0, 14, 7, 5, 0xc3d6e2, 0x6d8090, 0x9adce8, 0x4a5a78),
            // 3 西南图书馆
            Building::new(-44.4, 16.0, 12, 6, 3, 0xd8e4c2, 0x7c8b5e, 0x9adce8, 0x5e6b54),
            // 4 西北食堂
            Building::new(-46.0, -42.0, 14, 8, 3, 0xf0d8b0, 0xb87a4a, 0x9adce8, 0x8a4a3a),
            // 5 宿舍 A
            Building::new(-14.4, 42.0, 16, 6, 4, 0xe6d8c8, 0xa0765a, 0x9adce8, 0x6a5a72),
            // 6 宿舍 B
            Building::new(14.4, 42.0, 14, 6, 4, 0xf0e0c8, 0xa8785a, 0x9adce8, 0x6a5a72),
            // 7 艺术楼
            Building::new(-49.0, 44.0, 14, 8, 3, 0xf2d6d0, 0xb06a6a, 0x9adce8, 0x7a4a5a),
            // 8 钟楼（东侧地标）
            Building::new(42.0, -42.0, 7, 7, 7, 0xe8d8b8, 0x9a7a52, 0x9adce8, 0x4a5a78),
            // 9 门卫室（南门旁）
            Building::new(8.0, 62.0, 6, 4, 2, 0xe0e6ea, 0x6d8090, 0x9adce8, 0x5a6a78),
        ];
        let total_blocks: u32 = buildings.iter().map(|b| b.initial_blocks).sum();
        let building_damage = vec![0u32; buildings.len()];

        let mut props = Vec::new();
        let tree = |x: f32, z: f32, h: f32| Prop {
            kind: PropKind::Tree,
            x,
            z,
            h,
            rot: 0.0,
            r: 0.65,
            alive: true,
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
            (20.0, 44.0, 4.5),
            (32.0, 46.0, 4.2),
            (45.0, 46.0, 4.6),
            (46.0, 10.0, 4.4),
            (34.0, 10.0, 4.1),
            (-30.0, 44.0, 4.3),
            (-10.0, 56.0, 4.5),
            (10.0, 54.0, 4.3),
            (-28.0, 58.0, 4.6),
            (28.0, 58.0, 4.4),
            (-48.0, -22.0, 4.5),
            (-34.0, -40.0, 4.2),
            (24.0, -40.0, 4.4),
            (52.0, -22.0, 4.3),
            (36.0, -22.0, 4.5),
            (-58.0, 14.0, 4.2),
            (56.0, 24.0, 4.4),
            (-2.0, -34.0, 4.6),
            (18.0, -34.0, 4.2),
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
            (-4.4, 46.0),
            (4.4, 46.0),
            (-4.4, 60.0),
            (4.4, 60.0),
            (-20.0, 7.0),
            (20.0, 7.0),
            (-44.0, 8.0),
            (44.0, 8.0),
            (-30.0, 38.0),
            (30.0, 38.0),
            (-16.0, -36.0),
            (16.0, -36.0),
            (-30.0, -40.0),
            (34.0, -40.0),
        ] {
            props.push(Prop { kind: PropKind::Lamp, x, z, h: 4.8, rot: 0.0, r: 0.28, alive: true });
        }
        props.push(Prop { kind: PropKind::Flagpole, x: -7.0, z: -10.5, h: 8.6, rot: 0.0, r: 0.35, alive: true });
        for (x, z, rot) in [
            (6.2, 20.0, 0.0),
            (-6.2, 36.0, PI),
            (17.0, 39.0, PI),
            (-16.0, 20.0, 0.0),
            (16.0, 20.0, 0.0),
            (-2.0, 52.0, 0.0),
            (2.0, 66.0, PI),
            (-22.0, 52.0, 0.0),
        ] {
            props.push(Prop { kind: PropKind::Bench, x, z, h: 0.8, rot, r: 0.9, alive: true });
        }
        for (x, z) in [(11.5, 26.0), (11.5, 46.0), (-20.0, 32.0)] {
            props.push(Prop { kind: PropKind::Hoop, x, z, h: 3.2, rot: 0.0, r: 0.4, alive: true });
        }

        // 校车与小汽车（可被炸毁/撞毁）
        let vehicles = vec![
            Vehicle { x: -22.0, z: 62.0, heading: PI * 0.5, bus: true, alive: true, burn: 0.0 },
            Vehicle { x: 22.0, z: 58.0, heading: FRAC_PI_2, bus: false, alive: true, burn: 0.0 },
            Vehicle { x: 40.0, z: 6.0, heading: 0.0, bus: false, alive: true, burn: 0.0 },
            Vehicle { x: -40.0, z: 6.0, heading: PI, bus: true, alive: true, burn: 0.0 },
            Vehicle { x: 24.0, z: -34.0, heading: 0.0, bus: false, alive: true, burn: 0.0 },
            Vehicle { x: -24.0, z: -30.0, heading: FRAC_PI_2 * 3.0, bus: false, alive: true, burn: 0.0 },
            Vehicle { x: 52.0, z: 46.0, heading: PI, bus: false, alive: true, burn: 0.0 },
        ];

        Self {
            buildings,
            props,
            vehicles,
            tank: Tank::default(),
            shells: Vec::new(),
            fx: Vec::new(),
            rubble: Vec::new(),
            emitters: Vec::new(),
            decals: vec![0u8; DECAL_N * DECAL_N],
            rng: seed ^ 0x5EED_BEEF,
            walls_broken: 0,
            total_blocks,
            shells_fired: 0,
            explosions: 0,
            hit_blocks: 0,
            hit_timer: 0.0,
            shake: 0.0,
            shadow_dirty: true,
            props_dirty: false,
            vehicles_dirty: false,
            rubble_dirty: false,
            building_damage,
            props_destroyed: 0,
            vehicles_destroyed: 0,
            ap_pierces: 0,
            mg_fired: 0,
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

    pub fn cycle_shell(&mut self) -> ShellKind {
        self.tank.shell = match self.tank.shell {
            ShellKind::He => ShellKind::Ap,
            ShellKind::Ap => ShellKind::He,
            ShellKind::Mg => ShellKind::He,
        };
        self.tank.shell
    }

    pub fn set_shell(&mut self, k: ShellKind) {
        self.tank.shell = k;
    }

    #[inline]
    fn decal_idx(&self, x: f32, z: f32) -> Option<usize> {
        if x < -DECAL_HALF || x >= DECAL_HALF || z < -DECAL_HALF || z >= DECAL_HALF {
            return None;
        }
        let px = ((x + DECAL_HALF) / (2.0 * DECAL_HALF) * DECAL_N as f32) as usize;
        let pz = ((z + DECAL_HALF) / (2.0 * DECAL_HALF) * DECAL_N as f32) as usize;
        Some(pz.min(DECAL_N - 1) * DECAL_N + px.min(DECAL_N - 1))
    }

    /// 焦痕贴花（0..=127，叠加取最大值），永久保留。
    pub fn stamp_scorch(&mut self, x: f32, z: f32, radius: f32, strength: u8) {
        let scale = DECAL_N as f32 / (2.0 * DECAL_HALF);
        let cx = (x + DECAL_HALF) * scale;
        let cz = (z + DECAL_HALF) * scale;
        let rp = (radius * scale).max(1.2);
        let r = rp.ceil() as i32;
        let (ix, iz) = (cx as i32, cz as i32);
        for dz in -r..=r {
            let pz = iz + dz;
            if pz < 0 || pz >= DECAL_N as i32 {
                continue;
            }
            for dx in -r..=r {
                let px = ix + dx;
                if px < 0 || px >= DECAL_N as i32 {
                    continue;
                }
                let ddx = px as f32 + 0.5 - cx;
                let ddz = pz as f32 + 0.5 - cz;
                let d = (ddx * ddx + ddz * ddz).sqrt();
                if d < rp {
                    let k = 1.0 - d / rp;
                    let v = ((strength as f32) * (0.35 + 0.65 * k)) as u8;
                    let idx = pz as usize * DECAL_N + px as usize;
                    if self.decals[idx] < 128 && self.decals[idx] < v {
                        self.decals[idx] = v.min(127);
                    }
                }
            }
        }
    }

    /// 履带印（128..=255），随坦克行驶永久留下。
    pub fn stamp_tread(&mut self, x: f32, z: f32) {
        if let Some(i) = self.decal_idx(x, z) {
            if self.decals[i] < 128 {
                self.decals[i] = 200;
            } else {
                self.decals[i] = self.decals[i].max(205);
            }
        }
    }

    fn kill_prop(&mut self, pi: usize) {
        if !self.props[pi].alive {
            return;
        }
        self.props[pi].alive = false;
        self.props_destroyed += 1;
        self.props_dirty = true;
        self.shadow_dirty = true;
        let p = self.props[pi];
        let color = match p.kind {
            PropKind::Tree => 0x4c8a4f,
            PropKind::Lamp => 0xfff2b0,
            PropKind::Flagpole => 0xd23b2e,
            PropKind::Bench => 0x9a6a3c,
            PropKind::Hoop => 0xf2f2ee,
        };
        let n = if p.kind == PropKind::Tree { 8 } else { 5 };
        for i in 0..n {
            let a = i as f32 * 1.3 + p.x;
            let speed = 2.0 + (i % 3) as f32 * 1.5;
            self.fx.push(Fx {
                kind: FxKind::Debris,
                pos: Vec3::new(p.x, 0.6 + (i % 4) as f32 * 0.4, p.z),
                vel: Vec3::new(a.cos() * speed, 3.0 + (i % 3) as f32 * 1.8, a.sin() * speed),
                age: 0.0,
                life: 3.0 + (i % 2) as f32 * 2.0,
                size: 0.0,
                color: if i % 2 == 0 { color } else { 0x6a4a2c },
                rot: Vec3::new(a, a * 0.7, a * 1.3),
                rot_vel: Vec3::new(4.0, 5.0, 3.0),
                half: Vec3::new(0.16, 0.14, 0.12),
            });
        }
        for _ in 0..4 {
            self.fx.push(Fx {
                kind: FxKind::Smoke,
                pos: Vec3::new(p.x, p.h * 0.4, p.z),
                vel: Vec3::new((p.x * 7.0).sin() * 0.8, 1.2, (p.z * 5.0).cos() * 0.8),
                age: 0.0,
                life: 0.7,
                size: 0.30,
                color: 0xb9b3a6,
                rot: Vec3::ZERO,
                rot_vel: Vec3::ZERO,
                half: Vec3::ZERO,
            });
        }
    }

    fn destroy_vehicle(&mut self, vi: usize) {
        if !self.vehicles[vi].alive {
            return;
        }
        self.vehicles[vi].alive = false;
        self.vehicles[vi].burn = 16.0;
        self.vehicles_destroyed += 1;
        self.vehicles_dirty = true;
        self.shadow_dirty = true;
        let v = self.vehicles[vi];
        let pos = Vec3::new(v.x, 1.1, v.z);
        self.explode(pos, if v.bus { 3.3 } else { 2.5 });
        self.emitters.push(Emitter { pos: Vec3::new(v.x, 1.6, v.z), life: 16.0, timer: 0.0, hot: true });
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
            t.mg_cd = (t.mg_cd - dt).max(0.0);
            t.track_cd -= dt;

            let (sh, ch) = t.heading.sin_cos();
            let nx = t.x + sh * t.speed * dt;
            let nz = t.z - ch * t.speed * dt;
            let out = nx.abs() > CAMPUS_HALF || nz.abs() > CAMPUS_HALF;
            if !out && !self.tank_blocked(nx, nz, t.heading) {
                t.x = nx;
                t.z = nz;
                if t.speed.abs() > 0.6 && t.track_cd <= 0.0 {
                    t.track_cd = 0.055;
                    // 左右两条履带印
                    self.stamp_tread(t.x - ch * 1.03, t.z - sh * 1.03);
                    self.stamp_tread(t.x + ch * 1.03, t.z + sh * 1.03);
                }
            } else {
                t.speed *= -0.2;
                t.bump = 1.0;
                if t.speed.abs() > 3.0 {
                    self.shake = self.shake.max(0.3);
                }
            }
            self.tank = t;
        }

        // ---------- 坦克撞毁道具 / 车辆（撞上就碎，永久消失） ----------
        {
            let (tx, tz) = (self.tank.x, self.tank.z);
            let mut hit_props = Vec::new();
            for (i, p) in self.props.iter().enumerate() {
                if !p.alive {
                    continue;
                }
                let dx = tx - p.x;
                let dz = tz - p.z;
                let min_d = 1.45 + p.r;
                if dx * dx + dz * dz < min_d * min_d {
                    hit_props.push(i);
                }
            }
            for i in hit_props {
                self.kill_prop(i);
                self.tank.speed *= 0.82;
            }
            let mut hit_veh = Vec::new();
            for (i, v) in self.vehicles.iter().enumerate() {
                if !v.alive {
                    continue;
                }
                let r = if v.bus { 3.6 } else { 2.0 };
                let dx = tx - v.x;
                let dz = tz - v.z;
                if dx * dx + dz * dz < (r + 1.2) * (r + 1.2) {
                    hit_veh.push(i);
                }
            }
            for i in hit_veh {
                self.destroy_vehicle(i);
                self.tank.speed *= 0.55;
            }
        }

        // ---------- 开炮（HE / AP 主炮，F 机枪） ----------
        if c.fire && self.tank.cooldown <= 0.0 {
            let (muzzle, dir) = self.muzzle_pos();
            let kind = if self.tank.shell == ShellKind::Ap { ShellKind::Ap } else { ShellKind::He };
            self.tank.cooldown = if kind == ShellKind::Ap { FIRE_COOLDOWN * 1.15 } else { FIRE_COOLDOWN };
            self.tank.recoil = 1.0;
            self.shells_fired += 1;
            let speed = if kind == ShellKind::Ap { AP_SPEED } else { SHELL_SPEED };
            self.shells.push(Shell {
                pos: muzzle,
                vel: dir * speed,
                life: 0.0,
                trail_cd: 0.0,
                dead: false,
                kind,
                pierce: 4,
                mg: false,
            });
            self.shake = self.shake.max(if kind == ShellKind::Ap { 0.7 } else { 0.55 });
            self.spawn_muzzle_fx(muzzle, dir, kind == ShellKind::Ap);
        }
        if c.mg && self.tank.mg_cd <= 0.0 {
            let (muzzle, dir) = self.muzzle_pos();
            self.tank.mg_cd = MG_COOLDOWN;
            self.mg_fired += 1;
            let jitter = Vec3::new(
                (self.mg_fired as f32 * 12.9898).sin() * 0.022,
                (self.mg_fired as f32 * 7.233).cos() * 0.02,
                0.0,
            );
            let d = (dir + jitter).normalize();
            self.shells.push(Shell {
                pos: muzzle + d * 0.4,
                vel: d * MG_SPEED,
                life: 0.0,
                trail_cd: 0.0,
                dead: false,
                kind: ShellKind::Mg,
                pierce: 1,
                mg: true,
            });
            self.shake = self.shake.max(0.12);
            for _ in 0..2 {
                self.fx.push(Fx {
                    kind: FxKind::Fire,
                    pos: muzzle + d * 0.3,
                    vel: d * 2.0,
                    age: 0.0,
                    life: 0.08,
                    size: 0.20,
                    color: 0xffe9a0,
                    rot: Vec3::ZERO,
                    rot_vel: Vec3::ZERO,
                    half: Vec3::ZERO,
                });
            }
        }

        // ---------- 炮弹推进 + 命中检测 ----------
        // 事件：0 = HE 爆炸, 1 = AP 穿甲爆破, 2 = MG 小爆, 3 = 地面小焦痕
        let mut events: Vec<(u8, Vec3, f32)> = Vec::new();
        let mut kill_props: Vec<usize> = Vec::new();
        let mut kill_veh: Vec<usize> = Vec::new();
        let mut pierce_events = 0u32;
        {
            let World { shells, buildings, props, vehicles, fx, rng, .. } = self;
            for s in shells.iter_mut() {
                let g = match s.kind {
                    ShellKind::He => 6.0,
                    ShellKind::Ap => 2.2,
                    ShellKind::Mg => 1.4,
                };
                s.vel.y -= g * dt;
                s.life += dt;
                s.trail_cd -= dt;
                if s.trail_cd <= 0.0 {
                    s.trail_cd = match s.kind {
                        ShellKind::He => 0.028,
                        ShellKind::Ap => 0.016,
                        ShellKind::Mg => 0.045,
                    };
                    *rng ^= *rng << 13;
                    *rng ^= *rng >> 17;
                    *rng ^= *rng << 5;
                    let jitter = ((*rng & 0xFF) as f32 / 255.0 - 0.5) * 0.12;
                    let (size, col, life) = match s.kind {
                        ShellKind::He => (0.11, 0xd8d2c4, 0.34),
                        ShellKind::Ap => (0.07, 0xffd08a, 0.16),
                        ShellKind::Mg => (0.045, 0xc8c4ba, 0.14),
                    };
                    fx.push(Fx {
                        kind: FxKind::Smoke,
                        pos: s.pos + Vec3::new(jitter, jitter, jitter),
                        vel: Vec3::new(0.0, 0.35, 0.0),
                        age: 0.0,
                        life,
                        size,
                        color: col,
                        rot: Vec3::ZERO,
                        rot_vel: Vec3::ZERO,
                        half: Vec3::ZERO,
                    });
                }
                // 子步推进：高速 AP 弹一帧可飞 1.4m，必须细分才能稳定命中薄墙，避免穿模
                let travel = s.vel * dt;
                let step_len = travel.length();
                let steps = ((step_len / 0.22).ceil() as usize).clamp(1, 10);
                let step = travel * (1.0 / steps as f32);
                'sub: for _ in 0..steps {
                    s.pos = s.pos + step;
                    if s.pos.y <= 0.12 {
                        let p = Vec3::new(s.pos.x, 0.22, s.pos.z);
                        events.push((match s.kind {
                            ShellKind::He => 0,
                            ShellKind::Ap => 1,
                            ShellKind::Mg => 2,
                        }, p, 0.0));
                        if s.kind != ShellKind::He {
                            events.push((3, p, 0.0));
                        }
                        s.dead = true;
                        break 'sub;
                    }
                    if buildings.iter().any(|b| b.solid_at_point(s.pos)) {
                        match s.kind {
                            ShellKind::He => {
                                events.push((0, s.pos, 0.0));
                                s.dead = true;
                            }
                            ShellKind::Ap => {
                                if s.pierce > 0 {
                                    pierce_events += 1;
                                    events.push((1, s.pos, 0.0));
                                    s.pierce -= 1;
                                    // 向前推进一小步，下一帧已在被炸开的通道内
                                    s.pos = s.pos + s.vel * (1.0 / 60.0) * 0.55;
                                    if s.pierce == 0 {
                                        s.dead = true;
                                    }
                                } else {
                                    s.dead = true;
                                }
                            }
                            ShellKind::Mg => {
                                events.push((2, s.pos, 0.0));
                                s.dead = true;
                            }
                        }
                        break 'sub;
                    }
                    let mut hit_p = None;
                    for (pi, p) in props.iter().enumerate() {
                        if !p.alive {
                            continue;
                        }
                        let dx = s.pos.x - p.x;
                        let dz = s.pos.z - p.z;
                        let rr = p.r + if s.mg { 0.0 } else { 0.25 };
                        if dx * dx + dz * dz < rr * rr && s.pos.y < p.h + 0.2 {
                            hit_p = Some(pi);
                            break;
                        }
                    }
                    if let Some(pi) = hit_p {
                        kill_props.push(pi);
                        if s.kind == ShellKind::He {
                            events.push((0, s.pos, 0.0));
                            s.dead = true;
                            break 'sub;
                        } else if s.kind == ShellKind::Mg {
                            s.dead = true;
                            break 'sub;
                        }
                        s.pos = s.pos + step * 2.0;
                        break 'sub;
                    }
                    let mut hit_v = None;
                    for (vi, v) in vehicles.iter().enumerate() {
                        if !v.alive {
                            continue;
                        }
                        let r = if v.bus { 3.0 } else { 1.7 };
                        let dx = s.pos.x - v.x;
                        let dz = s.pos.z - v.z;
                        if dx * dx + dz * dz < r * r && s.pos.y < 2.9 {
                            hit_v = Some(vi);
                            break;
                        }
                    }
                    if let Some(vi) = hit_v {
                        kill_veh.push(vi);
                        if s.kind != ShellKind::Ap {
                            s.dead = true;
                            break 'sub;
                        }
                        s.pos = s.pos + step * 2.0;
                        break 'sub;
                    }
                }
                let lim = CAMPUS_HALF + 14.0;
                if s.life > 4.5 || s.pos.x.abs() > lim || s.pos.z.abs() > lim {
                    s.dead = true;
                }
            }
            shells.retain(|s| !s.dead);
        }
        self.ap_pierces += pierce_events;
        for i in kill_props {
            self.kill_prop(i);
        }
        for i in kill_veh {
            self.destroy_vehicle(i);
        }
        for (kind, pos, _) in events {
            match kind {
                0 => self.explode(pos, SHELL_RADIUS),
                1 => self.explode_light(pos, AP_RADIUS, 0.8),
                2 => self.explode_light(pos, MG_RADIUS, 0.35),
                _ => {
                    self.stamp_scorch(pos.x, pos.z, 0.55, 70);
                }
            }
        }

        // ---------- 烟源 / 残骸余烬 ----------
        {
            let mut spawns: Vec<(Vec3, bool)> = Vec::new();
            for e in self.emitters.iter_mut() {
                e.life -= dt;
                e.timer -= dt;
                if e.timer <= 0.0 && e.life > 0.0 {
                    e.timer = if e.hot { 0.10 } else { 0.24 };
                    spawns.push((e.pos, e.hot));
                }
            }
            self.emitters.retain(|e| e.life > 0.0);
            for v in self.vehicles.iter_mut() {
                if !v.alive {
                    v.burn = (v.burn - dt).max(0.0);
                }
            }
            for (pos, hot) in spawns {
                let r1 = (self.now_rand() & 0xFF) as f32;
                let r2 = (self.now_rand() & 0xFF) as f32;
                self.fx.push(Fx {
                    kind: FxKind::Smoke,
                    pos: pos + Vec3::new(r1 * 0.002 - 0.25, 0.0, r2 * 0.002 - 0.25),
                    vel: Vec3::new(0.0, 1.3 + r1 * 0.0008, 0.0),
                    age: 0.0,
                    life: 1.6,
                    size: 0.30,
                    color: 0x525252,
                    rot: Vec3::ZERO,
                    rot_vel: Vec3::ZERO,
                    half: Vec3::ZERO,
                });
                if hot {
                    self.fx.push(Fx {
                        kind: FxKind::Fire,
                        pos,
                        vel: Vec3::new(0.0, 1.2, 0.0),
                        age: 0.0,
                        life: 0.30,
                        size: 0.42,
                        color: 0xffb43c,
                        rot: Vec3::ZERO,
                        rot_vel: Vec3::ZERO,
                        half: Vec3::ZERO,
                    });
                }
            }
        }

        // ---------- 粒子/碎片物理 ----------
        self.update_fx(dt);

        self.hit_timer = (self.hit_timer - dt).max(0.0);
        self.shake = (self.shake - dt * 2.2).max(0.0);
    }

    fn now_rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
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
        for (bi, b) in self.buildings.iter_mut().enumerate() {
            let r = b.blast(pos, radius);
            if !r.is_empty() {
                if bi < self.building_damage.len() {
                    self.building_damage[bi] += r.len() as u32;
                }
                removed.extend(r);
            }
        }
        let broken = removed.len() as u32;
        if broken > 0 {
            self.walls_broken += broken;
            self.hit_blocks = broken;
            self.hit_timer = 1.6;
            self.shadow_dirty = true;
        }
        // 爆炸波及范围内的道具与车辆（永久损毁）
        let mut hit_props = Vec::new();
        for (i, p) in self.props.iter().enumerate() {
            if p.alive {
                let dx = p.x - pos.x;
                let dz = p.z - pos.z;
                if dx * dx + dz * dz < (radius + p.r * 0.5) * (radius + p.r * 0.5) {
                    hit_props.push(i);
                }
            }
        }
        for i in hit_props {
            self.kill_prop(i);
        }
        let mut hit_veh = Vec::new();
        for (i, v) in self.vehicles.iter().enumerate() {
            if v.alive {
                let r = if v.bus { 3.0 } else { 1.8 };
                let dx = v.x - pos.x;
                let dz = v.z - pos.z;
                if dx * dx + dz * dz < (radius + r) * (radius + r) {
                    hit_veh.push(i);
                }
            }
        }
        for i in hit_veh {
            self.destroy_vehicle(i);
        }
        self.add_rubble(&removed, pos);
        self.stamp_scorch(pos.x, pos.z, radius * 1.45, 118);
        // 余烬烟源：爆炸后持续冒烟一阵子
        self.emitters.push(Emitter {
            pos: Vec3::new(pos.x, pos.y.max(0.4) + 0.2, pos.z),
            life: 7.0,
            timer: 0.05,
            hot: radius > 2.0,
        });
        self.shake = self.shake.max(1.0);
        self.spawn_explosion_fx(pos, &removed);
    }

    /// 轻型爆破（AP 穿甲 / 机枪）：只清小块、少量火花，不生成大火球。
    fn explode_light(&mut self, pos: Vec3, radius: f32, weight: f32) {
        self.explosions += 1;
        let mut removed: Vec<RemovedBlock> = Vec::new();
        for (bi, b) in self.buildings.iter_mut().enumerate() {
            let r = b.blast(pos, radius);
            if !r.is_empty() {
                if bi < self.building_damage.len() {
                    self.building_damage[bi] += r.len() as u32;
                }
                removed.extend(r);
            }
        }
        let broken = removed.len() as u32;
        if broken > 0 {
            self.walls_broken += broken;
            self.hit_blocks = broken;
            self.hit_timer = 1.2;
            self.shadow_dirty = true;
        }
        let mut hit_props = Vec::new();
        for (i, p) in self.props.iter().enumerate() {
            if p.alive {
                let dx = p.x - pos.x;
                let dz = p.z - pos.z;
                if dx * dx + dz * dz < (radius + p.r * 0.5) * (radius + p.r * 0.5) {
                    hit_props.push(i);
                }
            }
        }
        for i in hit_props {
            self.kill_prop(i);
        }
        self.add_rubble(&removed, pos);
        self.stamp_scorch(pos.x, pos.z, radius * 1.2, (95.0 * weight) as u8);
        let mut rng = LocalRng(self.rng);
        let zero = Vec3::ZERO;
        let n_spark = ((10.0 * weight) as usize).max(3);
        for _ in 0..n_spark {
            let a = rng.f() * 2.0 * PI;
            let speed = 4.0 + rng.f() * 7.0 * weight;
            self.fx.push(Fx {
                kind: FxKind::Spark,
                pos: pos + Vec3::new(rng.s() * 0.2, rng.f() * 0.2, rng.s() * 0.2),
                vel: Vec3::new(a.cos() * speed, 2.0 + rng.f() * 4.0, a.sin() * speed),
                age: 0.0,
                life: 0.25 + rng.f() * 0.3,
                size: 0.05,
                color: 0xffe08a,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        for _ in 0..2 {
            self.fx.push(Fx {
                kind: FxKind::Smoke,
                pos: pos + Vec3::new(rng.s() * 0.4, rng.f() * 0.3, rng.s() * 0.4),
                vel: Vec3::new(rng.s() * 0.8, 0.9 + rng.f(), rng.s() * 0.8),
                age: 0.0,
                life: 0.35 + rng.f() * 0.25,
                size: 0.26 * weight + 0.12,
                color: 0x777777,
                rot: zero,
                rot_vel: zero,
                half: zero,
            });
        }
        self.rng = rng.0;
        self.shake = self.shake.max(0.35 * weight);
    }

    /// 把消失的砖块采样成永久瓦砾堆（贴地小石块），上限 RUBBLE_MAX。
    fn add_rubble(&mut self, removed: &[RemovedBlock], pos: Vec3) {
        if removed.is_empty() {
            return;
        }
        let mut rng = LocalRng(self.rng);
        let take = removed.len().min(28);
        let stride = (removed.len() / take).max(1);
        let mut added = 0;
        for k in 0..take {
            let rb = removed[(k * stride) % removed.len()];
            if rb.kind == 2 && rng.f() < 0.6 {
                continue;
            }
            let dx = rb.center.x - pos.x;
            let dz = rb.center.z - pos.z;
            let len = (dx * dx + dz * dz).sqrt().max(0.1);
            let rad = (0.6 + rng.f() * 2.4).min(len + 0.4);
            let px = pos.x + dx / len * rad + rng.s() * 0.5;
            let pz = pos.z + dz / len * rad + rng.s() * 0.5;
            let hy = 0.07 + rng.f() * 0.10;
            self.rubble.push(RubblePiece {
                pos: Vec3::new(px, hy, pz),
                half: Vec3::new(0.14 + rng.f() * 0.26, hy, 0.14 + rng.f() * 0.26),
                color: if rb.kind == 2 { 0x9adce8 } else { rb.color },
                yaw: rng.f() * PI,
            });
            added += 1;
        }
        if added > 0 {
            if self.rubble.len() > RUBBLE_MAX {
                let drop = self.rubble.len() - RUBBLE_MAX;
                self.rubble.drain(0..drop);
            }
            self.rubble_dirty = true;
        }
        self.rng = rng.0;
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

    fn spawn_muzzle_fx(&mut self, muzzle: Vec3, dir: Vec3, ap: bool) {
        let mut rng = LocalRng(self.rng);
        let zero = Vec3::ZERO;
        let flash = if ap { 1.25 } else { 1.0 };
        for _ in 0..2 {
            let p = muzzle + dir * 0.25 + Vec3::new(rng.s() * 0.1, rng.s() * 0.1, rng.s() * 0.1);
            let vel = dir * (3.0 + rng.f() * 2.0);
            let life = 0.14 + rng.f() * 0.08;
            let size = (0.36 + rng.f() * 0.16) * flash;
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
        assert_eq!(w.buildings.len(), 10);
        assert!(w.total_blocks > 2000, "total blocks = {}", w.total_blocks);
        assert!(w.props.iter().filter(|p| p.kind == PropKind::Tree).count() >= 15);
        assert!(w.props.iter().any(|p| p.kind == PropKind::Flagpole));
        assert!(w.vehicles.len() >= 6);
        assert!(w.decals.len() == DECAL_N * DECAL_N);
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
    fn ap_shell_pierces_multiple_walls() {
        let mut w = World::new(DEFAULT_SEED);
        w.set_shell(ShellKind::Ap);
        // 从主楼正前方对准主楼开一炮
        w.tank.x = 0.0;
        w.tank.z = -12.0;
        w.tank.heading = 0.0;
        w.tank.turret = 0.0;
        let mut fired = false;
        for _ in 0..90 {
            w.update(1.0 / 60.0, Controls { fire: true, ..Default::default() });
            if w.shells_fired > 0 {
                fired = true;
            }
            if w.ap_pierces >= 2 {
                break;
            }
        }
        assert!(fired);
        assert!(w.ap_pierces >= 2, "ap pierces = {}", w.ap_pierces);
        assert!(w.walls_broken > 0);
    }

    #[test]
    fn tank_crushes_props_and_shell_wrecks_vehicle() {
        let mut w = World::new(DEFAULT_SEED);
        assert!(w.props.iter().any(|p| p.alive));
        // 把坦克放到最近的一棵树旁，朝它开过去
        let (tx, tz) = {
            let p = w.props.iter().find(|p| p.kind == PropKind::Tree).unwrap();
            (p.x, p.z + 4.0)
        };
        w.tank.x = tx;
        w.tank.z = tz;
        w.tank.heading = 0.0;
        for _ in 0..75 {
            w.update(1.0 / 60.0, Controls { throttle: 1.0, ..Default::default() });
        }
        assert!(w.props_destroyed >= 1, "props destroyed = {} tank z={}", w.props_destroyed, w.tank.z);
        assert!(w.props.iter().any(|p| !p.alive));
        // 用 HE 炸一辆车
        let v = w.vehicles.iter().position(|v| v.alive).unwrap();
        let (vx, vz) = (w.vehicles[v].x, w.vehicles[v].z);
        w.explode(Vec3::new(vx, 1.1, vz), SHELL_RADIUS);
        assert!(w.vehicles_destroyed >= 1);
        assert!(!w.vehicles[v].alive || w.vehicles.iter().any(|v| !v.alive));
        // 残骸永久保留
        let dead = w.vehicles.iter().filter(|v| !v.alive).count();
        w.reset_tank();
        assert_eq!(dead, w.vehicles.iter().filter(|v| !v.alive).count());
    }

    #[test]
    fn decals_and_rubble_persist_after_reset() {
        let mut w = World::new(DEFAULT_SEED);
        w.explode(Vec3::new(0.0, 1.8, -18.2), SHELL_RADIUS);
        let scorch = w.decals.iter().filter(|&&d| d > 0 && d < 128).count();
        assert!(scorch > 0, "scorch marks should be stamped");
        assert!(!w.rubble.is_empty(), "rubble should persist");
        let rubble_n = w.rubble.len();
        // 坦克行驶留下履带印
        for _ in 0..80 {
            w.update(1.0 / 60.0, Controls { throttle: 1.0, ..Default::default() });
        }
        let tread = w.decals.iter().filter(|&&d| d >= 128).count();
        assert!(tread > 0, "tread marks = {tread}");
        // 重置坦克与长时间演化都不清除贴花和瓦砾
        w.reset_tank();
        for _ in 0..240 {
            w.update(1.0 / 60.0, Controls::default());
        }
        assert_eq!(w.rubble.len(), rubble_n);
        assert!(w.decals.iter().filter(|&&d| d >= 128).count() >= tread);
        // 瓦砾数量有上限
        for k in 0..200 {
            w.explode(Vec3::new(-10.0 + (k % 20) as f32, 1.5, -20.0), SHELL_RADIUS);
        }
        assert!(w.rubble.len() <= RUBBLE_MAX, "rubble = {}", w.rubble.len());
    }

    #[test]
    fn machine_gun_fires_rapidly() {
        let mut w = World::new(DEFAULT_SEED);
        for _ in 0..30 {
            w.update(1.0 / 60.0, Controls { mg: true, ..Default::default() });
        }
        assert!(w.mg_fired >= 3, "mg fired = {}", w.mg_fired);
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
