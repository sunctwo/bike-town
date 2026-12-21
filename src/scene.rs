//! 场景网格构建：程序化小镇静态几何、自行车+小孩动态几何、地面阴影贴图。
//! 所有几何都是运行时用三角形程序化生成的，没有任何模型/贴图素材。

use crate::math::{scale_color, Mat4, Vec3};
use crate::world::{Kind, World, WALL};
use std::f32::consts::{FRAC_PI_2, PI};

// ---------------- 调色板（与 v0.1.0 保持一致） ----------------
pub const WALLS: [u32; 6] = [0xf2e3c6, 0xe0b0b8, 0xbfd1e0, 0xd98e73, 0xc7d6b0, 0xefe6da];
pub const ROOFS: [u32; 6] = [0x9a4a3a, 0x5e6b54, 0x4a5a78, 0x6b5b8c, 0x8a6a3a, 0x54646e];
pub const TREE_G: [u32; 3] = [0x4c8a4f, 0x3b6e3f, 0xc9a24b];

pub const SKY_TOP: u32 = 0x86bff0;
pub const FOG_COLOR: u32 = 0xbfe0f7;
pub const SKY_HORIZON: u32 = FOG_COLOR;
pub const FOG_START: f32 = 110.0;
pub const FOG_END: f32 = 330.0;
pub const GRASS_COLOR: u32 = 0x7cb65b;
pub const ROAD_COLOR: u32 = 0x84878b;
pub const DASH_COLOR: u32 = 0xf5f0dc;
pub const FENCE_COLOR: u32 = 0x8a6a42;

// 太阳方向（从地面指向太阳，单位向量），与 v0.1.0 的 (35, 55, 22) 一致
pub const SUN_DIR: Vec3 = Vec3::new(0.51, 0.80, 0.32);
// 阳光在水平面上的投影比例：高度 h 的物体影子偏移 = (-SUN_OX*h, -SUN_OZ*h)
pub const SUN_OX: f32 = 0.6375;
pub const SUN_OZ: f32 = 0.40;

pub fn shadow_offset(h: f32) -> (f32, f32) {
    (-SUN_OX * h, -SUN_OZ * h)
}

/// 面法线 → 漫反射 + 半球环境光。
pub fn shade(base: u32, n: Vec3) -> u32 {
    let d = n.dot(SUN_DIR).max(0.0);
    let hemi = 0.5 + 0.5 * n.y.clamp(-1.0, 1.0);
    let light = 0.40 + 0.30 * hemi + 0.50 * d;
    scale_color(base, light)
}

/// 确定性伪随机噪声（用于颠簸抖动，避免依赖系统随机数）。
pub fn noise1(t: f32) -> f32 {
    let a = (t * 91.7).sin();
    let b = (t * 53.3 + 1.7).sin() * 0.6;
    (a + b) * 0.625 // 约 -1..1
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub normal: Vec3,
    /// 已经算好光照的 0xRRGGBB 颜色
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

// ---------------- 网格笔：往三角形列表里推基础几何体 ----------------
pub struct Pen<'a> {
    pub out: &'a mut Vec<Tri>,
    pub emissive: bool,
}

impl<'a> Pen<'a> {
    pub fn new(out: &'a mut Vec<Tri>) -> Self {
        Self { out, emissive: false }
    }

    /// 推一个三角形（按给定顶点顺序；法线由叉积得到）。
    pub fn tri(&mut self, xf: &Mat4, a: Vec3, b: Vec3, c: Vec3, base: u32) {
        let a = xf.transform_point(a);
        let b = xf.transform_point(b);
        let c = xf.transform_point(c);
        self.tri_world(a, b, c, base);
    }

    /// 推一个三角形，并用参考方向强制法线朝外（用于圆柱/肢体等易错的参数化）。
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

    fn tri_world(&mut self, a: Vec3, b: Vec3, c: Vec3, base: u32) {
        let n = (b - a).cross(c - a);
        let len = n.length();
        if len < 1e-10 {
            return;
        }
        let n = n * (1.0 / len);
        let color = if self.emissive { base } else { shade(base, n) };
        self.out.push(Tri { a, b, c, normal: n, color });
    }

    pub fn quad(&mut self, xf: &Mat4, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, base: u32) {
        self.tri(xf, p0, p1, p2, base);
        self.tri(xf, p0, p2, p3, base);
    }

    /// 长方体：center 为局部中心，hx/hy/hz 为半边长。
    pub fn box_local(&mut self, xf: &Mat4, center: Vec3, hx: f32, hy: f32, hz: f32, base: u32) {
        let c = center;
        let (x, y, z) = (hx, hy, hz);
        // +X
        self.quad(
            xf,
            c + Vec3::new(x, -y, -z),
            c + Vec3::new(x, y, -z),
            c + Vec3::new(x, y, z),
            c + Vec3::new(x, -y, z),
            base,
        );
        // -X
        self.quad(
            xf,
            c + Vec3::new(-x, -y, z),
            c + Vec3::new(-x, y, z),
            c + Vec3::new(-x, y, -z),
            c + Vec3::new(-x, -y, -z),
            base,
        );
        // +Y
        self.quad(
            xf,
            c + Vec3::new(-x, y, z),
            c + Vec3::new(x, y, z),
            c + Vec3::new(x, y, -z),
            c + Vec3::new(-x, y, -z),
            base,
        );
        // -Y
        self.quad(
            xf,
            c + Vec3::new(-x, -y, -z),
            c + Vec3::new(x, -y, -z),
            c + Vec3::new(x, -y, z),
            c + Vec3::new(-x, -y, z),
            base,
        );
        // +Z
        self.quad(
            xf,
            c + Vec3::new(-x, -y, z),
            c + Vec3::new(x, -y, z),
            c + Vec3::new(x, y, z),
            c + Vec3::new(-x, y, z),
            base,
        );
        // -Z
        self.quad(
            xf,
            c + Vec3::new(x, -y, -z),
            c + Vec3::new(-x, -y, -z),
            c + Vec3::new(-x, y, -z),
            c + Vec3::new(x, y, -z),
            base,
        );
    }

    /// 圆柱，沿局部 Y 轴，中心在原点。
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
            // 侧面
            self.tri(xf, b0, t0, t1, base);
            self.tri(xf, b0, t1, b1, base);
            // 顶盖（+Y）与底盖（-Y）
            self.tri(xf, Vec3::new(0.0, hy, 0.0), t1, t0, base);
            self.tri(xf, Vec3::new(0.0, -hy, 0.0), b0, b1, base);
        }
    }

    /// 圆锥：底面在 y=0（半径 r），顶点在 y=h。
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

    /// 棱锥（四棱屋顶）：底面 y=0，半边长 sx/sz，顶点在 (0,h,0)。
    pub fn pyramid(&mut self, xf: &Mat4, sx: f32, sz: f32, h: f32, base: u32) {
        let corners = [
            Vec3::new(-sx, 0.0, -sz),
            Vec3::new(sx, 0.0, -sz),
            Vec3::new(sx, 0.0, sz),
            Vec3::new(-sx, 0.0, sz),
        ];
        let apex = Vec3::new(0.0, h, 0.0);
        for i in 0..4 {
            let c0 = corners[i];
            let c1 = corners[(i + 1) % 4];
            self.tri(xf, c1, c0, apex, base);
        }
    }

    /// 椭球（lat 圈、lon 边），中心在局部原点。
    pub fn sphere(&mut self, xf: &Mat4, rx: f32, ry: f32, rz: f32, bands: u32, lon: u32, base: u32) {
        self.sphere_band(xf, rx, ry, rz, bands, lon, PI, base);
    }

    /// 顶部半球（0..π/2），用于头盔。
    pub fn half_sphere(&mut self, xf: &Mat4, rx: f32, ry: f32, rz: f32, bands: u32, lon: u32, base: u32) {
        self.sphere_band(xf, rx, ry, rz, bands, lon, FRAC_PI_2, base);
    }

    pub fn sphere_band(
        &mut self,
        xf: &Mat4,
        rx: f32,
        ry: f32,
        rz: f32,
        bands: u32,
        lon: u32,
        phi_max: f32,
        base: u32,
    ) {
        let pt = |phi: f32, theta: f32| -> Vec3 {
            let sp = phi.sin();
            Vec3::new(rx * sp * theta.cos(), ry * phi.cos(), rz * sp * theta.sin())
        };
        for b in 0..bands {
            let p0 = phi_max * b as f32 / bands as f32;
            let p1 = phi_max * (b + 1) as f32 / bands as f32;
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

    /// 圆环（轮平面 YZ，绕 X 轴滚动），中心在局部原点。
    pub fn torus_yz(&mut self, xf: &Mat4, major_r: f32, minor_r: f32, seg_u: u32, seg_v: u32, base: u32) {
        let p = |u: f32, v: f32| -> Vec3 {
            let rr = major_r + minor_r * v.cos();
            Vec3::new(minor_r * v.sin(), rr * u.cos(), rr * u.sin())
        };
        for i in 0..seg_u {
            let u0 = 2.0 * PI * i as f32 / seg_u as f32;
            let u1 = 2.0 * PI * (i + 1) as f32 / seg_u as f32;
            for j in 0..seg_v {
                let v0 = 2.0 * PI * j as f32 / seg_v as f32;
                let v1 = 2.0 * PI * (j + 1) as f32 / seg_v as f32;
                let a = p(u0, v0);
                let b = p(u1, v0);
                let c = p(u1, v1);
                let d = p(u0, v1);
                self.tri(xf, a, b, c, base);
                self.tri(xf, a, c, d, base);
            }
        }
    }

    /// 两端点之间的圆柱（用于车架、四肢）。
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
            // 每个三角形的参考方向 = 局部中点指向轴线的径向
            let mean = (a + b) * 0.5;
            for (p0, p1, p2) in [(a0p, a1p, b1p), (a0p, b1p, b0p)] {
                let m = (p0 + p1 + p2) * (1.0 / 3.0);
                let on_axis = mean + axis * (m - mean).dot(axis);
                self.tri_ref(xf, p0, p1, p2, m - on_axis, base);
            }
        }
    }
}

// ---------------- 静态小镇 ----------------
pub fn build_town(world: &World) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for it in &world.items {
        let mut tris = Vec::new();
        let mut pen = Pen::new(&mut tris);
        let xf = Mat4::translate(it.x, 0.0, it.z) * Mat4::rot_y(it.rot);
        match it.kind {
            Kind::House => {
                let ci = (it.extra as usize) % 6;
                let wall = WALLS[ci];
                let roof = ROOFS[ci];
                // 墙体
                pen.box_local(
                    &xf,
                    Vec3::new(0.0, it.h * 0.5, 0.0),
                    it.w * 0.5,
                    it.h * 0.5,
                    it.d * 0.5,
                    wall,
                );
                // 四棱屋顶（对齐墙体，略微出檐）
                let rs = it.w.max(it.d) * 0.62;
                let roof_xf = xf * Mat4::translate(0.0, it.h, 0.0);
                pen.pyramid(&roof_xf, rs, rs, 2.1, roof);
                // 门与窗贴在局部 +Z 面
                let zf = it.d * 0.5 + 0.02;
                pen.quad(
                    &xf,
                    Vec3::new(-0.45, 0.0, zf),
                    Vec3::new(0.45, 0.0, zf),
                    Vec3::new(0.45, 1.7, zf),
                    Vec3::new(-0.45, 1.7, zf),
                    0x5a3b2a,
                );
                for sx in [-1.0f32, 1.0] {
                    let wx = sx * it.w * 0.25;
                    pen.quad(
                        &xf,
                        Vec3::new(wx - 0.35, 1.3, zf),
                        Vec3::new(wx + 0.35, 1.3, zf),
                        Vec3::new(wx + 0.35, 2.1, zf),
                        Vec3::new(wx - 0.35, 2.1, zf),
                        0x9adce8,
                    );
                }
            }
            Kind::Tree => {
                let color = TREE_G[(it.extra as usize) % 3];
                let trunk_h = it.h * 0.55;
                let trunk_xf = Mat4::translate(it.x, trunk_h * 0.5, it.z);
                pen.cylinder(&trunk_xf, 0.16, trunk_h, 6, 0x7a5236);
                if it.extra as i32 == 2 {
                    let cone_xf = Mat4::translate(it.x, trunk_h, it.z);
                    pen.cone(&cone_xf, it.w, it.h * 0.5, 7, color);
                } else {
                    let ball_xf = Mat4::translate(it.x, trunk_h + it.h * 0.25, it.z);
                    pen.sphere(&ball_xf, it.w, it.h * 0.5, it.w, 5, 8, color);
                }
            }
            Kind::Lamp => {
                let pole_xf = xf * Mat4::translate(0.0, it.h * 0.5, 0.0);
                pen.cylinder(&pole_xf, 0.09, it.h, 6, 0x3d4450);
                let lamp_xf = xf * Mat4::translate(0.0, it.h + 0.12, 0.0);
                pen.emissive = true;
                pen.box_local(&lamp_xf, Vec3::ZERO, 0.2, 0.15, 0.2, 0xfff2b0);
                pen.emissive = false;
            }
            Kind::Bush => {
                let bx = Mat4::translate(it.x, 0.35, it.z) * Mat4::rot_y(it.rot);
                pen.sphere(&bx, 1.0, 0.7, 1.0, 4, 7, 0x5e8f4a);
            }
        }
        if let Some(chunk) = Chunk::from_tris(tris) {
            chunks.push(chunk);
        }
    }

    // 边界围栏
    {
        let mut tris = Vec::new();
        let mut pen = Pen::new(&mut tris);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(0.0, 0.55, WALL + 0.3), WALL + 0.6, 0.55, 0.5, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(0.0, 0.55, -WALL - 0.3), WALL + 0.6, 0.55, 0.5, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(WALL + 0.3, 0.55, 0.0), 0.5, 0.55, WALL + 0.6, FENCE_COLOR);
        pen.box_local(&Mat4::IDENTITY, Vec3::new(-WALL - 0.3, 0.55, 0.0), 0.5, 0.55, WALL + 0.6, FENCE_COLOR);
        if let Some(chunk) = Chunk::from_tris(tris) {
            chunks.push(chunk);
        }
    }

    // 云（确定性随机，9 团 × 3 球）
    {
        let mut rng = SimpleRng(0x00C1_0D5);
        for _ in 0..9 {
            let mut tris = Vec::new();
            let mut pen = Pen::new(&mut tris);
            let cx = (rng.f() - 0.5) * 440.0;
            let cz = (rng.f() - 0.5) * 440.0;
            let cy = 42.0 + rng.f() * 22.0;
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
            if let Some(chunk) = Chunk::from_tris(tris) {
                chunks.push(chunk);
            }
        }
    }

    chunks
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

// ---------------- 自行车 + 小孩 ----------------
const FRAME_RED: u32 = 0xd94f3d;
const DARK: u32 = 0x2b2b2b;
const SKIN: u32 = 0xe8b08e;
const SHIRT: u32 = 0x3e7bd6;
const PANTS: u32 = 0x35415a;
const TIRE: u32 = 0x222222;
const SADDLE: u32 = 0x4a3a30;
const PEDAL: u32 = 0x555a60;
const SHOE: u32 = 0xe05a4a;
const HELMET: u32 = 0xe04545;

fn wheel_with_spokes(pen: &mut Pen, xf: &Mat4) {
    pen.torus_yz(xf, 0.34, 0.045, 14, 5, TIRE);
    // 辐条：轮平面 YZ 内两根十字细条
    pen.box_local(xf, Vec3::ZERO, 0.012, 0.015, 0.31, DARK);
    pen.box_local(xf, Vec3::ZERO, 0.012, 0.31, 0.015, DARK);
    // 轮轴沿 X（圆柱默认沿 Y，绕 Z 转 90°）
    let hub = *xf * Mat4::rot_z(FRAC_PI_2);
    pen.cylinder(&hub, 0.04, 0.11, 8, DARK);
}

fn leg_ik(pen: &mut Pen, base: &Mat4, hip: Vec3, foot: Vec3, l: f32) {
    let mut d = foot - hip;
    let mut dist = d.length();
    let max_d = 2.0 * l - 0.03;
    if dist > max_d {
        d = d * (max_d / dist);
        dist = max_d;
    }
    dist = dist.max(0.1);
    let v2 = d.normalize();
    let a = dist * 0.5;
    let h = (l * l - a * a).max(0.0001).sqrt();
    // 膝盖朝车头方向（局部 -Z）弯曲
    let mut v3 = Vec3::new(1.0, 0.0, 0.0).cross(v2);
    if v3.z > 0.0 {
        v3 = -v3;
    }
    if v3.length() < 1e-3 {
        v3 = Vec3::new(0.0, 0.0, -1.0);
    }
    v3 = v3.normalize();
    let knee = hip + v2 * a + v3 * h;
    pen.limb(base, hip, knee, 0.05, 6, PANTS);
    pen.limb(base, knee, foot, 0.04, 6, SKIN);
}

pub fn build_bike(world: &World, now: f32, out: &mut Vec<Tri>) {
    out.clear();
    let p = &world.player;
    let mut pen = Pen::new(out);

    // 车体姿态（草地轻微颠簸 + 碰撞/落地抖动）
    let jitter = p.bump * 0.06;
    let y = if p.on_road { 0.0 } else { 0.03 * (now * 50.0).sin() } + jitter * noise1(now * 12.0);
    let pitch = if p.on_road { 0.0 } else { (now * 40.0).sin() * 0.02 };
    let base = Mat4::translate(p.x, y, p.z)
        * Mat4::rot_y(-p.heading)
        * Mat4::rot_z(p.lean)
        * Mat4::rot_x(pitch);

    // 车轮
    let rear = base * Mat4::translate(0.0, 0.34, 0.55) * Mat4::rot_x(-p.wheel);
    wheel_with_spokes(&mut pen, &rear);
    let front = base
        * Mat4::translate(0.0, 0.34, -0.55)
        * Mat4::rot_y(-p.steer_vis * 0.38)
        * Mat4::rot_x(-p.wheel);
    wheel_with_spokes(&mut pen, &front);

    // 车架
    let t = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    pen.limb(&base, t(0.0, 0.34, 0.02), t(0.0, 0.82, 0.26), 0.03, 6, FRAME_RED); // 座管
    pen.limb(&base, t(0.0, 0.82, 0.24), t(0.0, 0.86, -0.42), 0.026, 6, FRAME_RED); // 上管
    pen.limb(&base, t(0.0, 0.36, 0.02), t(0.0, 0.66, -0.44), 0.03, 6, FRAME_RED); // 下管
    pen.limb(&base, t(0.0, 0.60, -0.44), t(0.0, 0.92, -0.52), 0.034, 6, FRAME_RED); // 头管
    pen.limb(&base, t(0.0, 0.82, 0.26), t(0.0, 0.93, 0.30), 0.022, 6, DARK); // 座杆
    for sx in [-0.055f32, 0.055] {
        pen.limb(&base, t(sx, 0.70, -0.48), t(sx, 0.34, -0.55), 0.022, 6, DARK); // 前叉
        pen.limb(&base, t(sx, 0.34, 0.02), t(sx, 0.34, 0.55), 0.018, 6, FRAME_RED); // 后下叉
    }
    pen.box_local(
        &(base * Mat4::translate(0.0, 0.96, 0.31)),
        Vec3::ZERO,
        0.10,
        0.028,
        0.16,
        SADDLE,
    ); // 车座
    pen.limb(&base, t(-0.23, 0.98, -0.50), t(0.23, 0.98, -0.50), 0.022, 6, DARK); // 车把
    pen.limb(&base, t(-0.23, 0.98, -0.50), t(-0.14, 0.98, -0.50), 0.03, 6, DARK); // 左把套
    pen.limb(&base, t(0.14, 0.98, -0.50), t(0.23, 0.98, -0.50), 0.03, 6, DARK); // 右把套
    pen.limb(&base, t(0.0, 0.92, -0.52), t(0.0, 0.98, -0.50), 0.022, 6, DARK); // 立管

    // 中轴
    let bb = base * Mat4::translate(0.0, 0.34, 0.02) * Mat4::rot_z(FRAC_PI_2);
    pen.cylinder(&bb, 0.045, 0.10, 8, DARK);

    // 曲柄 / 踏板 / 双脚目标点
    let ph = p.pedal * 0.5;
    let (cr, cy, cz) = (0.17f32, 0.34f32, 0.02f32);
    let foot_l = t(0.13, cy - cr * ph.cos(), cz + cr * ph.sin());
    let foot_r = t(-0.13, cy + cr * ph.cos(), cz - cr * ph.sin());
    pen.limb(&base, t(0.06, cy, cz), t(0.12, foot_l.y, foot_l.z), 0.016, 6, DARK);
    pen.limb(&base, t(-0.06, cy, cz), t(-0.12, foot_r.y, foot_r.z), 0.016, 6, DARK);
    for f in [foot_l, foot_r] {
        let pf = base * Mat4::translate(f.x, f.y, f.z);
        pen.box_local(&pf, Vec3::ZERO, 0.055, 0.014, 0.10, PEDAL);
    }

    // 小孩：躯干、头、头盔
    let torso = base * Mat4::translate(0.0, 1.03, 0.18) * Mat4::rot_x(-0.22);
    pen.box_local(&torso, Vec3::ZERO, 0.13, 0.21, 0.09, SHIRT);
    let head = base * Mat4::translate(0.0, 1.30, 0.10);
    pen.sphere(&head, 0.15, 0.15, 0.15, 5, 8, SKIN);
    let helmet = base * Mat4::translate(0.0, 1.31, 0.10);
    pen.half_sphere(&helmet, 0.17, 0.17 * 0.85, 0.17, 3, 9, HELMET);

    // 手臂
    pen.limb(&base, t(0.14, 1.15, 0.20), t(0.20, 0.99, -0.48), 0.035, 6, SHIRT);
    pen.limb(&base, t(-0.14, 1.15, 0.20), t(-0.20, 0.99, -0.48), 0.035, 6, SHIRT);

    // 双腿 IK
    let hip_l = t(0.13, 0.84, 0.32);
    let hip_r = t(-0.13, 0.84, 0.32);
    leg_ik(&mut pen, &base, hip_l, foot_l, 0.37);
    leg_ik(&mut pen, &base, hip_r, foot_r, 0.37);
    // 鞋
    for f in [foot_l, foot_r] {
        let sf = base * Mat4::translate(f.x, f.y - 0.02, f.z - 0.01);
        pen.box_local(&sf, Vec3::ZERO, 0.05, 0.035, 0.12, SHOE);
    }
}

// ---------------- 地面阴影贴图 ----------------
pub const SHADOW_SIZE: usize = 2048;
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

        for it in &world.items {
            match it.kind {
                Kind::House => {
                    let (c, s) = it.rot.sin_cos();
                    let mut pts = Vec::with_capacity(8);
                    let top = it.h + 0.8;
                    let (ox, oz) = shadow_offset(top);
                    for (sx, sz) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                        let lx = sx * it.w * 0.5;
                        let lz = sz * it.d * 0.5;
                        // 与 Three.js rotation.y 一致：world x = x c + z s, world z = -x s + z c
                        let wx = it.x + lx * c + lz * s;
                        let wz = it.z - lx * s + lz * c;
                        pts.push(to_px(wx, wz));
                        pts.push(to_px(wx + ox, wz + oz));
                    }
                    let hull = convex_hull(pts);
                    fill_convex(&mut data, n, &hull, 255);
                }
                Kind::Tree => {
                    let (ox, oz) = shadow_offset(it.h * 0.75);
                    let (cx, cz) = to_px(it.x + ox, it.z + oz);
                    fill_circle(&mut data, n, cx, cz, it.w * 0.95 * scale, 255);
                    let (bx, bz) = to_px(it.x, it.z);
                    fill_circle(&mut data, n, bx, bz, 0.5 * scale, 200);
                }
                Kind::Lamp => {
                    let (ox, oz) = shadow_offset(it.h);
                    let (x0, z0) = to_px(it.x, it.z);
                    let (x1, z1) = to_px(it.x + ox, it.z + oz);
                    fill_segment(&mut data, n, x0, z0, x1, z1, 0.22 * scale, 230);
                }
                Kind::Bush => {
                    let (ox, oz) = shadow_offset(0.35);
                    let (cx, cz) = to_px(it.x + ox, it.z + oz);
                    fill_circle(&mut data, n, cx, cz, 0.75 * scale, 220);
                }
            }
        }
        // 围栏影子
        {
            let (ox, oz) = shadow_offset(1.1);
            let w = WALL + 0.3;
            let hw = 0.6 * scale;
            for e in 0..4 {
                let (x0, z0, x1, z1) = match e {
                    0 => (-w, w, w, w),
                    1 => (-w, -w, w, -w),
                    2 => (w, -w, w, w),
                    _ => (-w, -w, -w, w),
                };
                let (px0, pz0) = to_px(x0, z0);
                let (px1, pz1) = to_px(x1, z1);
                let (px0s, pz0s) = to_px(x0 + ox, z0 + oz);
                let (px1s, pz1s) = to_px(x1 + ox, z1 + oz);
                fill_segment(&mut data, n, px0, pz0, px1, pz1, hw, 255);
                fill_segment(&mut data, n, px0s, pz0s, px1s, pz1s, hw, 255);
            }
        }
        // 3x3 模糊柔化阴影边缘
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

    /// 最近邻采样（贴图已预先 3x3 模糊），返回 0..1 的阴影强度。
    pub fn sample(&self, x: f32, z: f32) -> f32 {
        let n = self.size as i32;
        let scale = n as f32 / (2.0 * self.half);
        let ix = ((x + self.half) * scale) as i32;
        let iy = ((z + self.half) * scale) as i32;
        if ix < 0 || iy < 0 || ix >= n || iy >= n {
            return 0.0;
        }
        self.data[iy as usize * n as usize + ix as usize] as f32 / 255.0
    }
}

fn convex_hull(mut pts: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.partial_cmp(&b.1).unwrap()));
    pts.dedup();
    if pts.len() <= 2 {
        return pts;
    }
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| -> f32 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f32, f32)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f32, f32)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn fill_convex(data: &mut [u8], n: usize, poly: &[(f32, f32)], val: u8) {
    if poly.len() < 3 {
        return;
    }
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for &(x, y) in poly {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let x0 = (min_x.floor() as i32).max(0);
    let x1 = (max_x.ceil() as i32).min(n as i32 - 1);
    let y0 = (min_y.floor() as i32).max(0);
    let y1 = (max_y.ceil() as i32).min(n as i32 - 1);
    // 多边形方向
    let mut area = 0.0f32;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        area += a.0 * b.1 - b.0 * a.1;
    }
    let sign = if area >= 0.0 { 1.0f32 } else { -1.0f32 };
    for y in y0..=y1 {
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let mut inside = true;
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                let cr = (b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0);
                if cr * sign < 0.0 {
                    inside = false;
                    break;
                }
            }
            if inside {
                let idx = y as usize * n + x as usize;
                if data[idx] < val {
                    data[idx] = val;
                }
            }
        }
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
