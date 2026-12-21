//! 场景几何构建：可破坏校园建筑、校园道具、坦克、炮弹/爆炸/碎片粒子、地面阴影贴图。

use crate::math::{mix_color, scale_color, Mat4, Vec3};
use crate::world::{Building, FxKind, PropKind, World, CAMPUS_HALF};
use std::f32::consts::{FRAC_PI_2, PI};

// ---------------- 常量与调色板 ----------------
pub const SKY_TOP: u32 = 0x86bff0;
pub const FOG_COLOR: u32 = 0xbfe0f7;
pub const SKY_HORIZON: u32 = FOG_COLOR;
pub const FOG_START: f32 = 105.0;
pub const FOG_END: f32 = 320.0;

pub const GRASS_COLOR: u32 = 0x77b65c;
pub const GRASS_FIELD: u32 = 0x6dbb55;
pub const TRACK_COLOR: u32 = 0xc25d48;
pub const LINE_COLOR: u32 = 0xf3ead8;
pub const PATH_COLOR: u32 = 0xd8cfba;
pub const PATH_LINE: u32 = 0xc4b8a0;
pub const FENCE_COLOR: u32 = 0x8a6a42;

pub const SUN_DIR: Vec3 = Vec3::new(0.51, 0.80, 0.32);
pub const SUN_OX: f32 = 0.6375;
pub const SUN_OZ: f32 = 0.40;

pub fn shadow_offset(h: f32) -> (f32, f32) {
    (-SUN_OX * h, -SUN_OZ * h)
}

pub fn shade(base: u32, n: Vec3) -> u32 {
    let d = n.dot(SUN_DIR).max(0.0);
    let hemi = 0.5 + 0.5 * n.y.clamp(-1.0, 1.0);
    let light = 0.40 + 0.30 * hemi + 0.50 * d;
    scale_color(base, light)
}

pub fn noise1(t: f32) -> f32 {
    let a = (t * 91.7).sin();
    let b = (t * 53.3 + 1.7).sin() * 0.6;
    (a + b) * 0.625
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub normal: Vec3,
    pub color: u32,
}

pub struct Chunk {
    pub center: Vec3,
    pub radius: f32,
    pub tris: Vec<Tri>,
}

impl Chunk {
    pub fn from_tris(tris: Vec<Tri>) -> Option<Self> {
        if tris.is_empty() {
            return None;
        }
        let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for t in &tris {
            for v in [t.a, t.b, t.c] {
                min.x = min.x.min(v.x);
                min.y = min.y.min(v.y);
                min.z = min.z.min(v.z);
                max.x = max.x.max(v.x);
                max.y = max.y.max(v.y);
                max.z = max.z.max(v.z);
            }
        }
        let center = (min + max) * 0.5;
        let radius = ((max - min) * 0.5).length();
        Some(Self { center, radius, tris })
    }
}

// ---------------- 基础几何生成 ----------------
pub struct Pen<'a> {
    pub out: &'a mut Vec<Tri>,
    pub emissive: bool,
}

impl<'a> Pen<'a> {
    pub fn new(out: &'a mut Vec<Tri>) -> Self {
        Self { out, emissive: false }
    }

    pub fn tri(&mut self, xf: &Mat4, a: Vec3, b: Vec3, c: Vec3, base: u32) {
        let a = xf.transform_point(a);
        let b = xf.transform_point(b);
        let c = xf.transform_point(c);
        let n = (b - a).cross(c - a);
        let len = n.length();
        if len < 1e-10 {
            return;
        }
        let n = n * (1.0 / len);
        let color = if self.emissive { base } else { shade(base, n) };
        self.out.push(Tri { a, b, c, normal: n, color });
    }

    pub fn tri_ref(&mut self, xf: &Mat4, a: Vec3, b: Vec3, c: Vec3, ref_local: Vec3, base: u32) {
        let wa = xf.transform_point(a);
        let mut wb = xf.transform_point(b);
        let mut wc = xf.transform_point(c);
        let mut n = (wb - wa).cross(wc - wa);
        let len = n.length();
        if len < 1e-10 {
            return;
        }
        n = n * (1.0 / len);
        let rw = xf.transform_dir(ref_local);
        if n.dot(rw) < 0.0 {
            std::mem::swap(&mut wb, &mut wc);
            n = -n;
        }
        let color = if self.emissive { base } else { shade(base, n) };
        self.out.push(Tri { a: wa, b: wb, c: wc, normal: n, color });
    }

    pub fn quad(&mut self, xf: &Mat4, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, base: u32) {
        self.tri(xf, p0, p1, p2, base);
        self.tri(xf, p0, p2, p3, base);
    }

    pub fn box_local(&mut self, xf: &Mat4, center: Vec3, hx: f32, hy: f32, hz: f32, base: u32) {
        let c = center;
        let (x, y, z) = (hx, hy, hz);
        self.quad(xf, c + Vec3::new(x, -y, -z), c + Vec3::new(x, y, -z), c + Vec3::new(x, y, z), c + Vec3::new(x, -y, z), base);
        self.quad(xf, c + Vec3::new(-x, -y, z), c + Vec3::new(-x, y, z), c + Vec3::new(-x, y, -z), c + Vec3::new(-x, -y, -z), base);
        self.quad(xf, c + Vec3::new(-x, y, z), c + Vec3::new(x, y, z), c + Vec3::new(x, y, -z), c + Vec3::new(-x, y, -z), base);
        self.quad(xf, c + Vec3::new(-x, -y, -z), c + Vec3::new(x, -y, -z), c + Vec3::new(x, -y, z), c + Vec3::new(-x, -y, z), base);
        self.quad(xf, c + Vec3::new(-x, -y, z), c + Vec3::new(x, -y, z), c + Vec3::new(x, y, z), c + Vec3::new(-x, y, z), base);
        self.quad(xf, c + Vec3::new(x, -y, -z), c + Vec3::new(-x, -y, -z), c + Vec3::new(-x, y, -z), c + Vec3::new(x, y, -z), base);
    }

    pub fn cylinder(&mut self, xf: &Mat4, r: f32, h: f32, seg: u32, base: u32) {
        let hy = h * 0.5;
        for i in 0..seg {
            let a0 = 2.0 * PI * i as f32 / seg as f32;
            let a1 = 2.0 * PI * (i + 1) as f32 / seg as f32;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let b0 = Vec3::new(r * c0, -hy, r * s0);
            let b1 = Vec3::new(r * c1, -hy, r * s1);
            let t0 = Vec3::new(r * c0, hy, r * s0);
            let t1 = Vec3::new(r * c1, hy, r * s1);
            self.tri(xf, b0, t0, t1, base);
            self.tri(xf, b0, t1, b1, base);
            self.tri(xf, Vec3::new(0.0, hy, 0.0), t1, t0, base);
            self.tri(xf, Vec3::new(0.0, -hy, 0.0), b0, b1, base);
        }
    }

    pub fn cone(&mut self, xf: &Mat4, r: f32, h: f32, seg: u32, base: u32) {
        let apex = Vec3::new(0.0, h, 0.0);
        for i in 0..seg {
            let a0 = 2.0 * PI * i as f32 / seg as f32;
            let a1 = 2.0 * PI * (i + 1) as f32 / seg as f32;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let p0 = Vec3::new(r * c0, 0.0, r * s0);
            let p1 = Vec3::new(r * c1, 0.0, r * s1);
            self.tri(xf, p1, p0, apex, base);
            self.tri(xf, Vec3::ZERO, p0, p1, base);
        }
    }

    pub fn sphere(&mut self, xf: &Mat4, rx: f32, ry: f32, rz: f32, bands: u32, lon: u32, base: u32) {
        let pt = |phi: f32, theta: f32| -> Vec3 {
            let sp = phi.sin();
            Vec3::new(rx * sp * theta.cos(), ry * phi.cos(), rz * sp * theta.sin())
        };
        for b in 0..bands {
            let p0 = PI * b as f32 / bands as f32;
            let p1 = PI * (b + 1) as f32 / bands as f32;
            for j in 0..lon {
                let t0 = 2.0 * PI * j as f32 / lon as f32;
                let t1 = 2.0 * PI * (j + 1) as f32 / lon as f32;
                let a = pt(p0, t0);
                let b_ = pt(p0, t1);
                let c = pt(p1, t1);
                let d = pt(p1, t0);
                self.tri(xf, a, b_, c, base);
                self.tri(xf, a, c, d, base);
            }
        }
    }

    pub fn limb(&mut self, xf: &Mat4, a: Vec3, b: Vec3, r: f32, seg: u32, base: u32) {
        let axis_v = b - a;
        let len = axis_v.length();
        if len < 1e-5 {
            return;
        }
        let axis = axis_v * (1.0 / len);
        let helper = if axis.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let u = axis.cross(helper).normalize();
        let v = axis.cross(u);
        let ring = |center: Vec3, ang: f32| -> Vec3 { center + (u * ang.cos() + v * ang.sin()) * r };
        for i in 0..seg {
            let a0 = 2.0 * PI * i as f32 / seg as f32;
            let a1 = 2.0 * PI * (i + 1) as f32 / seg as f32;
            let a0p = ring(a, a0);
            let a1p = ring(a, a1);
            let b0p = ring(b, a0);
            let b1p = ring(b, a1);
            let mean = (a + b) * 0.5;
            for (p0, p1, p2) in [(a0p, a1p, b1p), (a0p, b1p, b0p)] {
                let m = (p0 + p1 + p2) * (1.0 / 3.0);
                let on_axis = mean + axis * (m - mean).dot(axis);
                self.tri_ref(xf, p0, p1, p2, m - on_axis, base);
            }
        }
    }
}

fn hash_i(x: usize, y: usize, z: usize) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca6b)
        ^ (z as u32).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h
}

// ---------------- 可破坏建筑网格 ----------------
pub fn build_building(b: &Building) -> Option<Chunk> {
    let mut tris = Vec::new();
    let mut pen = Pen::new(&mut tris);
    for y in 0..=b.h {
        for z in 0..b.d {
            for x in 0..b.w {
                let i = b.idx(x, y, z);
                if !b.alive[i] {
                    continue;
                }
                let (c, half) = b.block_box(x, y, z);
                let base = b.color_of(x, y, z);
                // 每块砖轻微明暗差，碎裂后更清楚
                let tint = 0.94 + 0.12 * ((hash_i(x, y, z) & 0xFF) as f32 / 255.0);
                let color = scale_color(base, tint);
                // 朝向室内的面压暗：炸出缺口后能清楚看到「屋里是黑的」，
                // 断口侧面略暗，表现墙体厚度。
                let inner = scale_color(color, 0.30);
                let cut = scale_color(color, 0.70);
                let is_roof = y == b.h;
                let (x0, x1) = (x == 0, x == b.w - 1);
                let (z0, z1) = (z == 0, z == b.d - 1);
                let (fx, fy, fz) = (half.x, half.y, half.z);
                let xf = Mat4::translate(c.x, c.y, c.z);
                let p = |dx: f32, dy: f32, dz: f32| Vec3::new(dx * fx, dy * fy, dz * fz);
                // +X / -X
                let col_px = if is_roof || !x0 {
                    if !is_roof && (z0 || z1) { cut } else { color }
                } else {
                    inner
                };
                let col_nx = if is_roof || !x1 {
                    if !is_roof && (z0 || z1) { cut } else { color }
                } else {
                    inner
                };
                // +Y（顶）/ -Y（底）
                let col_py = color;
                let col_ny = if is_roof { inner } else { cut };
                // +Z / -Z
                let col_pz = if is_roof || !z0 {
                    if !is_roof && (x0 || x1) { cut } else { color }
                } else {
                    inner
                };
                let col_nz = if is_roof || !z1 {
                    if !is_roof && (x0 || x1) { cut } else { color }
                } else {
                    inner
                };
                pen.quad(&xf, p(1.0, -1.0, -1.0), p(1.0, 1.0, -1.0), p(1.0, 1.0, 1.0), p(1.0, -1.0, 1.0), col_px);
                pen.quad(&xf, p(-1.0, -1.0, 1.0), p(-1.0, 1.0, 1.0), p(-1.0, 1.0, -1.0), p(-1.0, -1.0, -1.0), col_nx);
                pen.quad(&xf, p(-1.0, 1.0, 1.0), p(1.0, 1.0, 1.0), p(1.0, 1.0, -1.0), p(-1.0, 1.0, -1.0), col_py);
                pen.quad(&xf, p(-1.0, -1.0, -1.0), p(1.0, -1.0, -1.0), p(1.0, -1.0, 1.0), p(-1.0, -1.0, 1.0), col_ny);
                pen.quad(&xf, p(-1.0, -1.0, 1.0), p(1.0, -1.0, 1.0), p(1.0, 1.0, 1.0), p(-1.0, 1.0, 1.0), col_pz);
                pen.quad(&xf, p(1.0, -1.0, -1.0), p(-1.0, -1.0, -1.0), p(-1.0, 1.0, -1.0), p(1.0, 1.0, -1.0), col_nz);
            }
        }
    }
    Chunk::from_tris(tris)
}

// ---------------- 校园道具（可被撞倒/炸毁，永久消失） ----------------
pub fn build_props(world: &World) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for (pi, p) in world.props.iter().enumerate() {
        if !p.alive {
            continue;
        }
        let mut tris = Vec::new();
        let mut pen = Pen::new(&mut tris);
        match p.kind {
            PropKind::Tree => {
                let trunk_h = p.h * 0.5;
                let trunk = Mat4::translate(p.x, trunk_h * 0.5, p.z);
                pen.cylinder(&trunk, 0.17, trunk_h, 6, 0x7a5236);
                let greens = [0x4c8a4f, 0x3b6e3f, 0x558f52];
                let g = greens[pi % 3];
                if pi % 5 == 4 {
                    let xf = Mat4::translate(p.x, trunk_h, p.z);
                    pen.cone(&xf, 1.25, p.h * 0.62, 7, g);
                } else {
                    let xf = Mat4::translate(p.x, trunk_h + p.h * 0.28, p.z);
                    pen.sphere(&xf, 1.25, p.h * 0.34, 1.25, 5, 8, g);
                }
            }
            PropKind::Lamp => {
                let pole = Mat4::translate(p.x, p.h * 0.5, p.z);
                pen.cylinder(&pole, 0.09, p.h, 6, 0x3d4450);
                let head = Mat4::translate(p.x, p.h + 0.12, p.z);
                pen.emissive = true;
                pen.box_local(&head, Vec3::ZERO, 0.2, 0.14, 0.2, 0xfff2b0);
                pen.emissive = false;
            }
            PropKind::Flagpole => {
                let pole = Mat4::translate(p.x, p.h * 0.5, p.z);
                pen.cylinder(&pole, 0.075, p.h, 8, 0xd8dbe0);
                let top = Mat4::translate(p.x, p.h + 0.12, p.z);
                pen.emissive = true;
                pen.sphere(&top, 0.14, 0.14, 0.14, 3, 6, 0xf0c94a);
                pen.emissive = false;
                let flag = Mat4::translate(p.x, p.h - 0.9, p.z);
                pen.box_local(&flag, Vec3::new(1.15, 0.0, 0.02), 1.05, 0.55, 0.025, 0xd23b2e);
                pen.emissive = true;
                pen.box_local(&flag, Vec3::new(0.72, 0.12, 0.06), 0.13, 0.13, 0.02, 0xf2d04a);
                pen.emissive = false;
            }
            PropKind::Bench => {
                let xf = Mat4::translate(p.x, 0.0, p.z) * Mat4::rot_y(p.rot);
                pen.box_local(&xf, Vec3::new(0.0, 0.42, 0.0), 0.95, 0.06, 0.30, 0x9a6a3c);
                pen.box_local(&xf, Vec3::new(0.0, 0.72, -0.28), 0.95, 0.26, 0.05, 0x8e6036);
                for sx in [-0.75f32, 0.75] {
                    pen.box_local(&xf, Vec3::new(sx, 0.21, 0.0), 0.06, 0.21, 0.26, 0x3d4450);
                }
            }
            PropKind::Hoop => {
                let pole = Mat4::translate(p.x, p.h * 0.5, p.z);
                pen.cylinder(&pole, 0.07, p.h, 6, 0x3d4450);
                let xf = Mat4::translate(p.x, 0.0, p.z);
                pen.box_local(&xf, Vec3::new(0.52, p.h + 0.15, 0.0), 0.05, 0.45, 0.62, 0xf2f2ee);
                pen.box_local(&xf, Vec3::new(0.52, p.h - 0.12, 0.0), 0.06, 0.06, 0.64, 0xd23b2e);
                pen.box_local(&xf, Vec3::new(0.95, p.h - 0.16, 0.0), 0.38, 0.035, 0.035, 0xe06a2e);
                pen.box_local(&xf, Vec3::new(1.30, p.h - 0.16, 0.0), 0.035, 0.035, 0.35, 0xe06a2e);
            }
        }
        if let Some(c) = Chunk::from_tris(tris) {
            chunks.push(c);
        }
    }

    // 校园围墙 + 南门
    {
        let mut tris = Vec::new();
        let mut pen = Pen::new(&mut tris);
        let e = CAMPUS_HALF + 1.5;
        let h = 1.4f32;
        let th = 0.3f32;
        // 北 / 西 / 东
        pen.box_local(&Mat4::IDENTITY, Vec3::new(0.0, h * 0.5, -e), e + 0.4, h * 0.5, th, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(-e, h * 0.5, 0.0), th, h * 0.5, e + 0.4, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(e, h * 0.5, 0.0), th, h * 0.5, e + 0.4, FENCE_COLOR);
        // 南侧留大门缺口
        let seg = (e - 4.6) * 0.5;
        pen.box_local(&Mat4::IDENTITY, Vec3::new(-(4.6 + seg), h * 0.5, e), seg, h * 0.5, th, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(4.6 + seg, h * 0.5, e), seg, h * 0.5, th, FENCE_COLOR);
        // 门柱与门楣
        for sx in [-4.9f32, 4.9] {
            pen.box_local(&Mat4::IDENTITY, Vec3::new(sx, 2.1, e), 0.55, 2.1, 0.55, 0xb05a45);
            pen.box_local(&Mat4::IDENTITY, Vec3::new(sx, 4.35, e), 0.68, 0.15, 0.68, 0xe8dcc2);
        }
        pen.box_local(&Mat4::IDENTITY, Vec3::new(0.0, 4.35, e), 5.4, 0.34, 0.38, 0xb05a45);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(0.0, 4.35, e - 0.34), 2.5, 0.55, 0.06, 0xf2ecd8);
        // 北门 / 西门 / 东门小门柱
        for (gx, gz) in [(0.0f32, -e), (-e, 0.0), (e, 0.0)] {
            pen.box_local(&Mat4::IDENTITY, Vec3::new(gx, 2.0, gz), 0.55, 2.0, 0.55, 0xb05a45);
        }
        if let Some(c) = Chunk::from_tris(tris) {
            chunks.push(c);
        }
    }

    // 云
    {
        let mut rng = SimpleRng(0x00C1_0D5);
        for _ in 0..9 {
            let mut tris = Vec::new();
            let mut pen = Pen::new(&mut tris);
            let cx = (rng.f() - 0.5) * 440.0;
            let cz = (rng.f() - 0.5) * 440.0;
            let cy = 44.0 + rng.f() * 22.0;
            for j in 0..3 {
                let px = cx + (j as f32 - 1.0) * 7.0 + (rng.f() - 0.5) * 2.0;
                let py = cy + (rng.f() - 0.5) * 2.0;
                let pz = cz + (rng.f() - 0.5) * 6.0;
                let rx = 9.0 + rng.f() * 7.0;
                let ry = 3.0 + rng.f() * 1.5;
                let rz = 6.0 + rng.f() * 4.0;
                let xf = Mat4::translate(px, py, pz);
                pen.sphere(&xf, rx, ry, rz, 4, 7, 0xffffff);
            }
            if let Some(c) = Chunk::from_tris(tris) {
                chunks.push(c);
            }
        }
    }
    chunks
}

// ---------------- 车辆（校车 / 小汽车；摧毁后变焦黑残骸） ----------------
pub fn build_vehicles(world: &World) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let car_colors = [0xd94b3d, 0x3d7fd9, 0xe8d8a0, 0x4aa86a, 0xd98a3d];
    for (vi, v) in world.vehicles.iter().enumerate() {
        let mut tris = Vec::new();
        let mut pen = Pen::new(&mut tris);
        let xf = Mat4::translate(v.x, 0.0, v.z) * Mat4::rot_y(-v.heading);
        if v.alive {
            if v.bus {
                // 校车：黄色长车身 + 白顶 + 黑窗带 + 车轮
                pen.box_local(&xf, Vec3::new(0.0, 1.55, 0.0), 1.25, 1.05, 3.7, 0xf2c12e);
                pen.box_local(&xf, Vec3::new(0.0, 2.68, 0.0), 1.18, 0.12, 3.55, 0xf4efe0);
                pen.box_local(&xf, Vec3::new(0.0, 0.72, 0.0), 1.28, 0.14, 3.75, 0x2e3238);
                for side in [-1.0f32, 1.0] {
                    pen.box_local(&xf, Vec3::new(side * 1.26, 1.85, 0.0), 0.03, 0.34, 3.25, 0x2f3b48);
                    pen.box_local(&xf, Vec3::new(side * 1.27, 1.25, 0.0), 0.025, 0.12, 3.3, 0xb5911c);
                }
                for wz in [-2.45f32, 2.45] {
                    for side in [-1.0f32, 1.0] {
                        let w = xf * Mat4::translate(side * 1.18, 0.52, wz) * Mat4::rot_z(FRAC_PI_2);
                        pen.cylinder(&w, 0.52, 0.34, 10, 0x1e2124);
                    }
                }
                pen.box_local(&xf, Vec3::new(0.0, 1.5, -3.72), 1.1, 0.8, 0.05, 0x9adce8);
                pen.emissive = true;
                for side in [-0.85f32, 0.85] {
                    pen.box_local(&xf, Vec3::new(side, 0.95, -3.76), 0.16, 0.12, 0.04, 0xfff2b0);
                }
                pen.emissive = false;
                pen.box_local(&xf, Vec3::new(0.0, 3.05, 0.0), 1.0, 0.05, 0.8, 0xf4efe0);
            } else {
                let col = car_colors[vi % car_colors.len()];
                pen.box_local(&xf, Vec3::new(0.0, 0.72, 0.0), 0.92, 0.42, 2.05, col);
                pen.box_local(&xf, Vec3::new(0.0, 1.30, 0.15), 0.78, 0.34, 1.05, scale_color(col, 0.92));
                pen.box_local(&xf, Vec3::new(0.0, 1.36, 0.15), 0.80, 0.22, 0.86, 0x27323d);
                pen.box_local(&xf, Vec3::new(0.0, 0.35, 0.0), 0.96, 0.10, 2.1, 0x24282c);
                for wz in [-1.3f32, 1.3] {
                    for side in [-1.0f32, 1.0] {
                        let w = xf * Mat4::translate(side * 0.88, 0.36, wz) * Mat4::rot_z(FRAC_PI_2);
                        pen.cylinder(&w, 0.36, 0.26, 8, 0x1b1e21);
                    }
                }
                pen.emissive = true;
                for side in [-0.62f32, 0.62] {
                    pen.box_local(&xf, Vec3::new(side, 0.78, -2.08), 0.16, 0.10, 0.04, 0xfff2b0);
                }
                pen.emissive = false;
            }
        } else {
            // 焦黑残骸：压扁、歪斜的车体骨架
            let tilt = Mat4::rot_z(0.09) * Mat4::rot_x(0.06);
            let wxf = xf * tilt;
            if v.bus {
                pen.box_local(&wxf, Vec3::new(0.0, 0.85, 0.0), 1.22, 0.75, 3.6, 0x262524);
                pen.box_local(&wxf, Vec3::new(0.0, 1.72, 0.2), 1.05, 0.22, 3.1, 0x2f2d2b);
                pen.box_local(&wxf, Vec3::new(0.0, 0.55, -3.7), 1.0, 0.5, 0.06, 0x1b1a19);
                for wz in [-2.4f32, 2.4] {
                    for side in [-1.0f32, 1.0] {
                        let w = wxf * Mat4::translate(side * 1.16, 0.42, wz) * Mat4::rot_z(FRAC_PI_2);
                        pen.cylinder(&w, 0.46, 0.30, 8, 0x151515);
                    }
                }
            } else {
                pen.box_local(&wxf, Vec3::new(0.0, 0.62, 0.0), 0.9, 0.30, 2.0, 0x242322);
                pen.box_local(&wxf, Vec3::new(0.0, 1.0, 0.15), 0.72, 0.20, 0.95, 0x2d2b29);
                for wz in [-1.25f32, 1.25] {
                    for side in [-1.0f32, 1.0] {
                        let w = wxf * Mat4::translate(side * 0.86, 0.3, wz) * Mat4::rot_z(FRAC_PI_2);
                        pen.cylinder(&w, 0.30, 0.24, 8, 0x141414);
                    }
                }
            }
        }
        if let Some(c) = Chunk::from_tris(tris) {
            chunks.push(c);
        }
    }
    chunks
}

// ---------------- 永久瓦砾堆网格 ----------------
pub fn build_rubble(world: &World) -> Option<Chunk> {
    if world.rubble.is_empty() {
        return None;
    }
    let mut tris = Vec::with_capacity(world.rubble.len() * 12);
    let mut pen = Pen::new(&mut tris);
    for r in &world.rubble {
        let xf = Mat4::translate(r.pos.x, r.pos.y, r.pos.z) * Mat4::rot_y(r.yaw);
        pen.box_local(&xf, Vec3::ZERO, r.half.x, r.half.y, r.half.z, r.color);
    }
    Chunk::from_tris(tris)
}

struct SimpleRng(u32);
impl SimpleRng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn f(&mut self) -> f32 {
        ((self.next() & 0xFFFF) as f32) / 65535.0
    }
}

// ---------------- 坦克 ----------------
const OLIVE: u32 = 0x5b6b40;
const OLIVE_D: u32 = 0x4d5c36;
const OLIVE_L: u32 = 0x66774a;
const TRACK_D: u32 = 0x2a2e2b;
const TRACK_L: u32 = 0x3f4540;
const GUN_D: u32 = 0x3e4c2c;

pub fn build_tank(world: &World, now: f32, out: &mut Vec<Tri>) {
    out.clear();
    let t = &world.tank;
    let jitter = t.bump * 0.05;
    let y = jitter * noise1(now * 14.0);
    let hull = Mat4::translate(t.x, y, t.z) * Mat4::rot_y(-t.heading);
    let t3 = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let mut pen = Pen::new(out);

    // 履带 + 负重轮
    for sx in [-1.03f32, 1.03] {
        let base = hull * Mat4::translate(sx, 0.0, 0.0);
        pen.box_local(&base, t3(0.0, 0.55, 0.0), 0.42, 0.5, 2.05, TRACK_D);
        pen.box_local(&base, t3(0.0, 1.04, 0.0), 0.36, 0.07, 1.92, TRACK_L);
        for wz in [-1.38f32, -0.46, 0.46, 1.38] {
            let wxf = base * Mat4::translate(0.0, 0.4, wz) * Mat4::rot_z(FRAC_PI_2);
            pen.cylinder(&wxf, 0.30, 0.88, 8, 0x4a4f4a);
        }
    }

    // 车体
    pen.box_local(&hull, t3(0.0, 1.0, 0.0), 1.05, 0.42, 1.95, OLIVE);
    pen.box_local(&hull, t3(0.0, 1.36, 0.15), 0.92, 0.28, 1.55, OLIVE_D);
    // 前装甲斜板
    let glacis = hull * Mat4::translate(0.0, 1.18, -1.72) * Mat4::rot_x(0.5);
    pen.box_local(&glacis, Vec3::ZERO, 0.98, 0.08, 0.55, OLIVE_L);
    // 车灯
    for sx in [-0.78f32, 0.78] {
        let lxf = hull * Mat4::translate(sx, 1.28, -1.86);
        pen.emissive = true;
        pen.box_local(&lxf, Vec3::ZERO, 0.12, 0.09, 0.05, 0xfff2b0);
        pen.emissive = false;
    }

    // 炮塔
    let turret = hull * Mat4::translate(0.0, 1.68, 0.15) * Mat4::rot_y(-t.turret);
    pen.cylinder(&turret, 0.72, 0.16, 12, OLIVE_D);
    let body = turret * Mat4::translate(0.0, 0.36, 0.0);
    pen.box_local(&body, Vec3::ZERO, 0.78, 0.30, 0.88, OLIVE);
    pen.box_local(&body, t3(0.0, 0.35, 0.06), 0.52, 0.10, 0.58, OLIVE_L);
    // 舱盖
    let hatch = body * Mat4::translate(0.26, 0.50, 0.24);
    pen.cylinder(&hatch, 0.24, 0.10, 10, OLIVE_D);
    // 天线
    pen.limb(&turret, t3(0.42, 0.55, 0.55), t3(0.52, 1.95, 0.74), 0.022, 4, 0x2b2b2b);
    // 红星（两侧）
    pen.box_local(&body, t3(0.79, 0.06, 0.12), 0.025, 0.15, 0.15, 0xd23b2e);
    pen.box_local(&body, t3(-0.79, 0.06, 0.12), 0.025, 0.15, 0.15, 0xd23b2e);

    // 炮管（开炮后坐）
    let rec = t.recoil * 0.35;
    let mantlet = body * Mat4::translate(0.0, 0.12, -0.95) * Mat4::rot_x(FRAC_PI_2);
    pen.cylinder(&mantlet, 0.23, 0.42, 10, OLIVE_D);
    pen.limb(
        &body,
        t3(0.0, 0.12, -0.85),
        t3(0.0, 0.12, -3.35 + rec),
        0.115,
        8,
        OLIVE_D,
    );
    let brake = body * Mat4::translate(0.0, 0.12, -3.12 + rec) * Mat4::rot_x(FRAC_PI_2);
    pen.cylinder(&brake, 0.17, 0.44, 10, GUN_D);
}

// ---------------- 炮弹 + 爆炸/碎片粒子 ----------------
pub fn build_fx(world: &World, out: &mut Vec<Tri>) {
    out.clear();
    let mut pen = Pen::new(out);
    pen.emissive = true;
    for s in &world.shells {
        let xf = Mat4::translate(s.pos.x, s.pos.y, s.pos.z);
        let (r, col) = match s.kind {
            crate::world::ShellKind::He => (0.16, 0xffd27a),
            crate::world::ShellKind::Ap => (0.11, 0xdaf4ff),
            crate::world::ShellKind::Mg => (0.07, 0xfff0b8),
        };
        pen.sphere(&xf, r, r, r, 3, 6, col);
    }
    for p in &world.fx {
        let t = (p.age / p.life).clamp(0.0, 1.0);
        match p.kind {
            FxKind::Fire => {
                let r = p.size * (1.0 + 1.5 * t) * (1.0 - 0.78 * t * t);
                let col = if t < 0.3 {
                    mix_color(0xfff6c0, 0xffb43c, t / 0.3)
                } else if t < 0.72 {
                    mix_color(0xffb43c, 0xe44a1e, (t - 0.3) / 0.42)
                } else {
                    mix_color(0xe44a1e, 0x4a2c20, (t - 0.72) / 0.28)
                };
                let xf = Mat4::translate(p.pos.x, p.pos.y, p.pos.z);
                pen.emissive = true;
                pen.sphere(&xf, r, r, r, 3, 6, col);
                pen.emissive = false;
            }
            FxKind::Smoke => {
                let r = p.size * (1.0 + 1.6 * t);
                let col = mix_color(0x3c3c3c, 0x9c9c9c, t);
                let xf = Mat4::translate(p.pos.x, p.pos.y, p.pos.z) * Mat4::rot_y(p.age * 0.7);
                pen.sphere(&xf, r, r, r, 3, 5, col);
            }
            FxKind::Spark => {
                let col = mix_color(0xfff2b0, 0xff5a20, t);
                let r = p.size * (1.0 - 0.45 * t);
                let xf = Mat4::translate(p.pos.x, p.pos.y, p.pos.z);
                pen.emissive = true;
                pen.box_local(&xf, Vec3::ZERO, r, r, r, col);
                pen.emissive = false;
            }
            FxKind::Debris => {
                let remain = p.life - p.age;
                let shrink = if remain < 0.5 {
                    (remain / 0.5).clamp(0.05, 1.0)
                } else {
                    1.0
                };
                let xf = Mat4::translate(p.pos.x, p.pos.y, p.pos.z)
                    * Mat4::rot_y(p.rot.y)
                    * Mat4::rot_x(p.rot.x)
                    * Mat4::rot_z(p.rot.z);
                pen.box_local(
                    &xf,
                    Vec3::ZERO,
                    p.half.x * shrink,
                    p.half.y * shrink,
                    p.half.z * shrink,
                    p.color,
                );
            }
        }
    }
}

// ---------------- 地面阴影贴图（随建筑破坏重建） ----------------
pub const SHADOW_SIZE: usize = 1024;
pub const SHADOW_HALF: f32 = 100.0;

pub struct ShadowMap {
    pub size: usize,
    pub half: f32,
    pub data: Vec<u8>,
}

impl ShadowMap {
    pub fn build(world: &World) -> Self {
        let n = SHADOW_SIZE;
        let half = SHADOW_HALF;
        let scale = n as f32 / (2.0 * half);
        let mut data = vec![0u8; n * n];
        let to_px = |x: f32, z: f32| -> (f32, f32) { ((x + half) * scale, (z + half) * scale) };

        // 建筑剩余方块逐个投影
        for b in &world.buildings {
            for y in 0..=b.h {
                for z in 0..b.d {
                    for x in 0..b.w {
                        if !b.alive[b.idx(x, y, z)] {
                            continue;
                        }
                        let (c, hf) = b.block_box(x, y, z);
                        let (ox, oz) = shadow_offset(c.y);
                        let val = match b.kind[b.idx(x, y, z)] {
                            3 => 235,
                            2 => 175,
                            _ => 225,
                        };
                        let hx = hf.x + 0.06;
                        let hz = hf.z + 0.06;
                        // 轴对齐阴影矩形：直接算像素边界，零分配（不再每块构造 Vec）
                        let x0 = (((c.x - hx + ox + half) * scale).floor() as i32).max(0);
                        let x1 = (((c.x + hx + ox + half) * scale).ceil() as i32).min(n as i32 - 1);
                        let y0 = (((c.z - hz + oz + half) * scale).floor() as i32).max(0);
                        let y1 = (((c.z + hz + oz + half) * scale).ceil() as i32).min(n as i32 - 1);
                        for py in y0..=y1 {
                            let row = &mut data[py as usize * n..(py as usize + 1) * n];
                            for px in x0..=x1 {
                                let cell = &mut row[px as usize];
                                if *cell < val {
                                    *cell = val;
                                }
                            }
                        }
                    }
                }
            }
        }

        // 道具影子（只投影仍然存活的）
        for p in &world.props {
            if !p.alive {
                continue;
            }
            match p.kind {
                PropKind::Tree => {
                    let (ox, oz) = shadow_offset(p.h * 0.62);
                    let (cx, cz) = to_px(p.x + ox, p.z + oz);
                    fill_circle(&mut data, n, cx, cz, 1.25 * scale, 210);
                    let (bx, bz) = to_px(p.x, p.z);
                    fill_circle(&mut data, n, bx, bz, 0.25 * scale, 200);
                }
                PropKind::Lamp => {
                    let (ox, oz) = shadow_offset(p.h);
                    let (x0, z0) = to_px(p.x, p.z);
                    let (x1, z1) = to_px(p.x + ox, p.z + oz);
                    fill_segment(&mut data, n, x0, z0, x1, z1, 0.18 * scale, 220);
                }
                PropKind::Flagpole => {
                    let (ox, oz) = shadow_offset(p.h);
                    let (x0, z0) = to_px(p.x, p.z);
                    let (x1, z1) = to_px(p.x + ox, p.z + oz);
                    fill_segment(&mut data, n, x0, z0, x1, z1, 0.14 * scale, 215);
                }
                PropKind::Bench => {
                    let (ox, oz) = shadow_offset(0.5);
                    let (cx, cz) = to_px(p.x + ox, p.z + oz);
                    fill_circle(&mut data, n, cx, cz, 0.9 * scale, 190);
                }
                PropKind::Hoop => {
                    let (ox, oz) = shadow_offset(p.h);
                    let (x0, z0) = to_px(p.x, p.z);
                    let (x1, z1) = to_px(p.x + ox, p.z + oz);
                    fill_segment(&mut data, n, x0, z0, x1, z1, 0.16 * scale, 190);
                }
            }
        }
        // 车辆影子
        for v in &world.vehicles {
            let (ox, oz) = shadow_offset(1.6);
            let (cx, cz) = to_px(v.x + ox, v.z + oz);
            let r = if v.bus { 2.6 } else { 1.5 };
            fill_circle(&mut data, n, cx, cz, r * scale, 215);
        }
        // 围墙
        {
            let e = CAMPUS_HALF + 1.5;
            let hw = 0.45 * scale;
            for (x0, z0, x1, z1) in [
                (-e, -e, e, -e),
                (-e, -e, -e, e),
                (e, -e, e, e),
                (-e, e, -4.6, e),
                (4.6, e, e, e),
            ] {
                let (ox, oz) = shadow_offset(1.2);
                let (px0, pz0) = to_px(x0 + ox, z0 + oz);
                let (px1, pz1) = to_px(x1 + ox, z1 + oz);
                fill_segment(&mut data, n, px0, pz0, px1, pz1, hw, 220);
            }
        }

        // 3x3 模糊
        let mut tmp = vec![0u8; n * n];
        for y in 0..n {
            for x in 0..n {
                let mut sum = 0u32;
                let mut cnt = 0u32;
                for dy in -1i32..=1 {
                    let yy = y as i32 + dy;
                    if yy < 0 || yy >= n as i32 {
                        continue;
                    }
                    for dx in -1i32..=1 {
                        let xx = x as i32 + dx;
                        if xx < 0 || xx >= n as i32 {
                            continue;
                        }
                        sum += data[yy as usize * n + xx as usize] as u32;
                        cnt += 1;
                    }
                }
                tmp[y * n + x] = (sum / cnt) as u8;
            }
        }
        Self { size: n, half, data: tmp }
    }
}

fn fill_circle(data: &mut [u8], n: usize, cx: f32, cy: f32, r: f32, val: u8) {
    let x0 = ((cx - r).floor() as i32).max(0);
    let x1 = ((cx + r).ceil() as i32).min(n as i32 - 1);
    let y0 = ((cy - r).floor() as i32).max(0);
    let y1 = ((cy + r).ceil() as i32).min(n as i32 - 1);
    let r2 = r * r;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= r2 {
                let idx = y as usize * n + x as usize;
                if data[idx] < val {
                    data[idx] = val;
                }
            }
        }
    }
}

fn fill_segment(data: &mut [u8], n: usize, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, val: u8) {
    let min_x = ((x0.min(x1) - r).floor() as i32).max(0);
    let max_x = ((x0.max(x1) + r).ceil() as i32).min(n as i32 - 1);
    let min_y = ((y0.min(y1) - r).floor() as i32).max(0);
    let max_y = ((y0.max(y1) + r).ceil() as i32).min(n as i32 - 1);
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let r2 = r * r;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0);
            let qx = x0 + dx * t;
            let qy = y0 + dy * t;
            let ddx = px - qx;
            let ddy = py - qy;
            if ddx * ddx + ddy * ddy <= r2 {
                let idx = y as usize * n + x as usize;
                if data[idx] < val {
                    data[idx] = val;
                }
            }
        }
    }
}

// 供 ground 使用的田径场中心
pub const TRACK_CX: f32 = 34.0;
pub const TRACK_CZ: f32 = 26.0;
pub const TRACK_HALF_LEN: f32 = 10.0;
pub const TRACK_OUTER: f32 = 8.6;
pub const TRACK_INNER: f32 = 3.5;
