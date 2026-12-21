//! 纯 Rust 软件 3D 渲染器（无 Three.js / 无 WebGL / 无 GPU）：
//! 天空+校园地面逐行/逐像素求值、三角形光栅化、z-buffer、雾、可重建阴影贴图、点阵字 HUD。

use crate::math::{scale_color, smoothstep, Vec3};
use crate::scene::{
    build_building, build_fx, build_props, build_tank, Chunk, ShadowMap, Tri,
    FOG_COLOR, FOG_END, FOG_START, GRASS_COLOR, GRASS_FIELD, LINE_COLOR, PATH_COLOR, PATH_LINE,
    SKY_HORIZON, SKY_TOP, SUN_OX, SUN_OZ, TRACK_COLOR, TRACK_CX, TRACK_CZ, TRACK_HALF_LEN,
    TRACK_INNER, TRACK_OUTER,
};
use crate::world::World;

const NEAR: f32 = 0.18;

pub struct Camera {
    pub eye: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub tan_half: f32,
    pub aspect: f32,
}

impl Camera {
    pub fn look_at(eye: Vec3, target: Vec3, fov_deg: f32, aspect: f32) -> Self {
        let forward = (target - eye).normalize();
        let right = forward.cross(Vec3::UP).normalize();
        let up = right.cross(forward);
        let tan_half = (fov_deg.to_radians() * 0.5).tan();
        Self { eye, forward, right, up, tan_half, aspect }
    }
    #[inline]
    pub fn to_view(&self, p: Vec3) -> Vec3 {
        let d = p - self.eye;
        Vec3::new(d.dot(self.right), d.dot(self.up), d.dot(self.forward))
    }
}

pub struct HudState {
    pub speed_kmh: u32,
    pub shells: u32,
    pub walls_broken: u32,
    pub cooldown: f32,
    pub help_alpha: f32,
    pub hit_blocks: u32,
    pub hit_alpha: f32,
}

pub struct Renderer {
    pub width: usize,
    pub height: usize,
    pub fb: Vec<u32>,
    depth: Vec<f32>,
    shadow: ShadowMap,
    prop_chunks: Vec<Chunk>,
    building_chunks: Vec<Option<Chunk>>,
    tank_tris: Vec<Tri>,
    fx_tris: Vec<Tri>,
    sky_lut: Vec<u32>,
}

impl Renderer {
    pub fn new(width: usize, height: usize, world: &mut World) -> Self {
        let width = width.max(16);
        let height = height.max(16);
        let prop_chunks = build_props(world);
        let mut building_chunks = Vec::with_capacity(world.buildings.len());
        for b in world.buildings.iter_mut() {
            building_chunks.push(build_building(b));
            b.dirty = false;
        }
        let shadow = ShadowMap::build(world);
        world.shadow_dirty = false;
        let mut sky_lut = Vec::with_capacity(64);
        for i in 0..64 {
            let t = i as f32 / 63.0;
            sky_lut.push(crate::math::mix_color(SKY_HORIZON, SKY_TOP, t.powf(0.75)));
        }
        Self {
            width,
            height,
            fb: vec![0; width * height],
            depth: vec![0.0; width * height],
            shadow,
            prop_chunks,
            building_chunks,
            tank_tris: Vec::with_capacity(4096),
            fx_tris: Vec::with_capacity(16384),
            sky_lut,
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let width = width.max(16);
        let height = height.max(16);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        self.fb.resize(width * height, 0);
        self.depth.resize(width * height, 0.0);
    }

    pub fn render(&mut self, world: &mut World, cam: &Camera, now: f32, hud: &HudState) {
        // 建筑被炸后：更新阴影贴图 + 重建对应建筑的网格
        if world.shadow_dirty {
            self.shadow = ShadowMap::build(world);
            world.shadow_dirty = false;
        }
        if self.building_chunks.len() != world.buildings.len() {
            self.building_chunks.resize_with(world.buildings.len(), || None);
        }
        for (i, b) in world.buildings.iter_mut().enumerate() {
            if b.dirty {
                self.building_chunks[i] = build_building(b);
                b.dirty = false;
            }
        }

        self.draw_sky_ground(world, cam);

        let w = self.width;
        let h = self.height;
        let focal = 0.5 * h as f32 / cam.tan_half;
        let tan_x = cam.tan_half * cam.aspect;
        let tan_y = cam.tan_half;

        // 静态场景（道具 + 建筑）
        {
            let Renderer { fb, depth, prop_chunks, building_chunks, .. } = self;
            for chunk in prop_chunks.iter().chain(building_chunks.iter().filter_map(|c| c.as_ref())) {
                let c = cam.to_view(chunk.center);
                let r = chunk.radius;
                if c.z + r < NEAR || c.z - r > FOG_END {
                    continue;
                }
                let zc = (c.z + r).max(0.0);
                if c.x.abs() - r > zc * tan_x || c.y.abs() - r > zc * tan_y * 1.2 {
                    continue;
                }
                for tri in &chunk.tris {
                    raster_tri(tri, cam, w, h, focal, fb, depth);
                }
            }
        }

        // 坦克
        build_tank(world, now, &mut self.tank_tris);
        {
            let Renderer { fb, depth, tank_tris, .. } = self;
            for tri in tank_tris.iter() {
                raster_tri(tri, cam, w, h, focal, fb, depth);
            }
        }
        // 炮弹 + 爆炸/烟/火星/碎片
        build_fx(world, &mut self.fx_tris);
        {
            let Renderer { fb, depth, fx_tris, .. } = self;
            for tri in fx_tris.iter() {
                raster_tri(tri, cam, w, h, focal, fb, depth);
            }
        }

        self.draw_hud(hud);
    }

    fn draw_sky_ground(&mut self, world: &World, cam: &Camera) {
        let w = self.width;
        let h = self.height;
        let tan_x = cam.tan_half * cam.aspect;
        let eye = cam.eye;
        let shadow = &self.shadow;
        let lut = &self.sky_lut;
        let tank = &world.tank;
        let (sox, soz) = (-SUN_OX * 0.9, -SUN_OZ * 0.9);
        let (bsx, bsz) = (tank.x + sox, tank.z + soz);
        let (sin_h, cos_h) = tank.heading.sin_cos();
        let (fwd_x, fwd_z) = (sin_h, -cos_h);
        let (right_x, right_z) = (cos_h, sin_h);
        // 阴影贴图采样参数（提到循环外）
        let sh_n = shadow.size as i32;
        let sh_half = shadow.half;
        let sh_scale = sh_n as f32 / (2.0 * sh_half);
        let sh_data = &shadow.data;

        let da = 2.0 * tan_x / w as f32;
        let a0 = -tan_x + 0.5 * da;

        for y in 0..h {
            let ndc_y = 1.0 - 2.0 * (y as f32 + 0.5) / h as f32;
            let b = ndc_y * cam.tan_half;
            let bx = cam.forward.x + cam.up.x * b;
            let by = cam.forward.y + cam.up.y * b;
            let bz = cam.forward.z + cam.up.z * b;
            let row = y * w;

            if by >= -1e-5 {
                let len = (bx * bx + by * by + bz * bz).sqrt().max(1e-6);
                let el = (by / len).clamp(0.0, 1.0);
                let t = (el * 1.55).clamp(0.0, 1.0);
                let col = lut[(t * 63.0) as usize];
                self.fb[row..row + w].fill(col);
                self.depth[row..row + w].fill(0.0);
                continue;
            }

            let t = -eye.y / by;
            if t <= 0.0 {
                self.fb[row..row + w].fill(FOG_COLOR);
                self.depth[row..row + w].fill(0.0);
                continue;
            }
            let inv_t = 1.0 / t;
            if t >= FOG_END {
                self.fb[row..row + w].fill(FOG_COLOR);
                self.depth[row..row + w].fill(inv_t);
                continue;
            }
            let fog_w = smoothstep(FOG_START, FOG_END, t);
            let fog_inv = 1.0 - fog_w;
            let has_fog = fog_w > 0.001;
            let (fog_r, fog_g, fog_b) = (
                ((FOG_COLOR >> 16) & 255) as f32,
                ((FOG_COLOR >> 8) & 255) as f32,
                (FOG_COLOR & 255) as f32,
            );
            let wx0 = eye.x + (bx + cam.right.x * a0) * t;
            let wz0 = eye.z + (bz + cam.right.z * a0) * t;
            let step_x = cam.right.x * da * t;
            let step_z = cam.right.z * da * t;
            let mut wx = wx0;
            let mut wz = wz0;
            let (fb_row, dep_row) = (
                &mut self.fb[row..row + w],
                &mut self.depth[row..row + w],
            );

            for x in 0..w {
                let mut col = ground_albedo(wx, wz);

                // 静态阴影贴图采样
                let six = ((wx + sh_half) * sh_scale) as i32;
                let siy = ((wz + sh_half) * sh_scale) as i32;
                let map_sh = if six >= 0 && siy >= 0 && six < sh_n && siy < sh_n {
                    sh_data[siy as usize * sh_n as usize + six as usize] as f32 * (1.0 / 255.0)
                } else {
                    0.0
                };

                // 坦克的动态投影（只在其附近计算，用乘法代替 powi）
                let ddx = wx - bsx;
                let ddz = wz - bsz;
                let mut darken = 1.0 - 0.42 * map_sh;
                if ddx * ddx + ddz * ddz < 22.0 {
                    let along = ddx * fwd_x + ddz * fwd_z;
                    let across = ddx * right_x + ddz * right_z;
                    let e = along * along * 0.21633 + across * across * 0.59172;
                    if e < 1.0 {
                        darken -= 0.30 * ((1.0 - e) * 1.5).min(1.0);
                    }
                    let cdx = wx - tank.x;
                    let cdz = wz - tank.z;
                    let ca = cdx * fwd_x + cdz * fwd_z;
                    let cr = cdx * right_x + cdz * right_z;
                    let e2 = ca * ca * 0.26298 + cr * cr * 0.71818;
                    if e2 < 1.0 {
                        darken -= 0.16 * (1.0 - e2) * 0.55;
                    }
                }
                if darken < 0.995 || has_fog {
                    let mut r = ((col >> 16) & 255) as f32;
                    let mut g = ((col >> 8) & 255) as f32;
                    let mut b_ = (col & 255) as f32;
                    if darken < 0.995 {
                        let d = darken.max(0.32);
                        r *= d;
                        g *= d;
                        b_ *= d;
                    }
                    if has_fog {
                        r = (r * fog_inv + fog_r * fog_w).min(255.0);
                        g = (g * fog_inv + fog_g * fog_w).min(255.0);
                        b_ = (b_ * fog_inv + fog_b * fog_w).min(255.0);
                    }
                    col = ((r as u32) << 16) | ((g as u32) << 8) | b_ as u32;
                }
                fb_row[x] = col;
                dep_row[x] = inv_t;
                wx += step_x;
                wz += step_z;
            }
        }
    }

    fn draw_hud(&mut self, hud: &HudState) {
        let w = self.width as i32;
        let h = self.height as i32;
        let fb = &mut self.fb;

        // 标题
        fill_round_rect(fb, w, h, 16, 16, 294, 84, 14, 0x141e2d, 0.55);
        draw_text(fb, w, h, 31, 26, "TANK SCHOOL", 4, 0xffffff, 1.0, true);
        draw_text(fb, w, h, 33, 66, "RUST - SOFTWARE 3D", 2, 0xffffff, 0.82, false);

        // 速度 / 炮弹 / 装填
        let sw = 140;
        let sh_ = 108;
        let sx = w - 16 - sw;
        let sy = h - 16 - sh_;
        fill_round_rect(fb, w, h, sx, sy, sw, sh_, 14, 0x141e2d, 0.55);
        let spd_s = hud.speed_kmh.to_string();
        let spd_scale = if spd_s.len() >= 3 { 4 } else { 5 };
        let spd_w = text_width(&spd_s, spd_scale);
        draw_text(fb, w, h, sx + sw - 16 - spd_w, sy + 8, &spd_s, spd_scale, 0xffffff, 1.0, true);
        let unit = "KM/H";
        let unit_w = text_width(unit, 2);
        draw_text(fb, w, h, sx + sw - 16 - unit_w, sy + 48, unit, 2, 0xffffff, 0.82, false);
        let shells_s = format!("SHELLS {}", hud.shells);
        let shell_w = text_width(&shells_s, 1);
        draw_text(fb, w, h, sx + sw - 16 - shell_w, sy + 72, &shells_s, 1, 0xffffff, 0.82, false);
        let ready = if hud.cooldown <= 0.001 {
            ("CANNON READY", 0x9adf7a)
        } else {
            ("RELOADING", 0xd0d0d0)
        };
        let rw = text_width(ready.0, 1);
        draw_text(fb, w, h, sx + sw - 16 - rw, sy + 86, ready.0, 1, ready.1, 0.95, false);

        // 破坏计数（强调永久）
        let line1 = format!("WALLS BROKEN {}", hud.walls_broken);
        let line2 = "PERMANENT - NO REPAIR";
        let tw = text_width(&line1, 2).max(text_width(line2, 1));
        let dw = tw + 58;
        let dh = 66;
        let dx = 16;
        let dy = h - 16 - dh;
        fill_round_rect(fb, w, h, dx, dy, dw, dh, 14, 0x141e2d, 0.55);
        fill_round_rect(fb, w, h, dx + 12, dy + 13, 10, 16, 4, 0xffb45e, 0.95);
        draw_text(fb, w, h, dx + 30, dy + 12, &line1, 2, 0xffffff, 0.95, false);
        draw_text(fb, w, h, dx + 30, dy + 40, line2, 1, 0xffb45e, 0.9, false);

        // 操作帮助
        if hud.help_alpha > 0.01 {
            let a = hud.help_alpha.clamp(0.0, 1.0);
            let lines = [
                "W / S: DRIVE     A / D: TURN",
                "Q / E: TURRET    SPACE: FIRE",
                "R: RESET TANK - WALLS STAY BROKEN",
            ];
            let lw = text_width(lines[0], 2).max(text_width(lines[1], 2)).max(text_width(lines[2], 2));
            let pw = (lw + 48) as i32;
            let ph = 96;
            let px = (w - pw) / 2;
            let py = 112.min((h - ph - 12).max(12));
            fill_round_rect(fb, w, h, px, py, pw, ph, 16, 0x141e2d, 0.55 * a);
            for (i, line) in lines.iter().enumerate() {
                let ltw = text_width(line, 2) as i32;
                let lx = (w - ltw) / 2;
                let ly = py + 16 + i as i32 * 24;
                draw_text(fb, w, h, lx, ly, line, 2, 0xffffff, a, false);
            }
        }

        // 命中提示
        if hud.hit_alpha > 0.01 && hud.hit_blocks > 0 {
            let a = hud.hit_alpha.clamp(0.0, 1.0);
            let msg = format!("WALL SHATTERED +{}", hud.hit_blocks);
            let tw = text_width(&msg, 3) as i32;
            let tx = (w - tw) / 2;
            let ty = (h as f32 * 0.16) as i32;
            draw_text(fb, w, h, tx, ty, &msg, 3, 0xffffff, a, true);
        }
    }
}

// ---------------- 校园地面颜色 ----------------
#[inline]
fn ground_albedo(wx: f32, wz: f32) -> u32 {
    // ---------- 田径场（红色跑道 + 绿茵球场） ----------
    if wx > TRACK_CX - TRACK_HALF_LEN - TRACK_OUTER - 0.3
        && wx < TRACK_CX + TRACK_HALF_LEN + TRACK_OUTER + 0.3
        && wz > TRACK_CZ - TRACK_OUTER - 0.3
        && wz < TRACK_CZ + TRACK_OUTER + 0.3
    {
        let tx = (wx - TRACK_CX).abs() - TRACK_HALF_LEN;
        let dx = if tx > 0.0 { tx } else { 0.0 };
        let dz = wz - TRACK_CZ;
        let d2 = dx * dx + dz * dz;
        let inner2 = TRACK_INNER * TRACK_INNER;
        if d2 < inner2 {
            // 球场白线（用平方距离比较代替 sqrt）
            let cx = wx - TRACK_CX;
            let c2 = cx * cx + dz * dz;
            let r0 = 2.2 - 0.07;
            let r1 = 2.2 + 0.07;
            if (cx.abs() < 0.07 && dz.abs() < 3.2) || (c2 > r0 * r0 && c2 < r1 * r1) {
                return LINE_COLOR;
            }
            return GRASS_FIELD;
        }
        if d2 < TRACK_OUTER * TRACK_OUTER {
            let d = d2.sqrt();
            let rel = d - TRACK_INNER;
            let f = rel * (1.0 / 1.275);
            if rel < 0.085 || (f - f.floor()) < 0.075 * (1.0 / 1.275) || d > TRACK_OUTER - 0.085 {
                return LINE_COLOR;
            }
            return TRACK_COLOR;
        }
    }

    // ---------- 校园铺装路面 / 广场 ----------
    let on_plaza = wx > -18.0 && wx < 18.0 && wz > -18.0 && wz < -6.0;
    let on_main_path = wx > -3.5 && wx < 3.5 && wz >= -18.0 && wz < 48.0;
    let on_cross_path = wz > 2.5 && wz < 7.5 && wx > -46.0 && wx < 46.0;
    if on_plaza || on_main_path || on_cross_path {
        // 1.6m 铺砖缝
        let fx = wx * 0.625;
        let fx = fx - fx.floor();
        let fz = wz * 0.625;
        let fz = fz - fz.floor();
        if fx.min(1.0 - fx) < 0.035 || fz.min(1.0 - fz) < 0.035 {
            return PATH_LINE;
        }
        return PATH_COLOR;
    }

    // ---------- 草地（廉价 3 档明暗变化） ----------
    let ix = (wx * 0.3).floor() as i32;
    let iz = (wz * 0.3).floor() as i32;
    let h = (ix as u32).wrapping_mul(374_761_393).wrapping_add((iz as u32).wrapping_mul(668_265_263));
    let step = ((h >> 13) & 3) as f32;
    scale_color(GRASS_COLOR, 0.955 + 0.022 * step)
}

// ---------------- 光栅化 ----------------
#[derive(Clone, Copy)]
struct ViewV {
    x: f32,
    y: f32,
    z: f32,
    fog: f32,
}
#[derive(Clone, Copy)]
struct ScreenV {
    x: f32,
    y: f32,
    inv_z: f32,
    fog: f32,
}

#[inline]
fn fog_of(z: f32) -> f32 {
    smoothstep(FOG_START, FOG_END, z)
}

fn raster_tri(tri: &Tri, cam: &Camera, w: usize, h: usize, focal: f32, fb: &mut [u32], depth: &mut [f32]) {
    let centroid = (tri.a + tri.b + tri.c) * (1.0 / 3.0);
    if tri.normal.dot(cam.eye - centroid) <= 0.0 {
        return;
    }
    let va = cam.to_view(tri.a);
    let vb = cam.to_view(tri.b);
    let vc = cam.to_view(tri.c);
    let poly = [
        ViewV { x: va.x, y: va.y, z: va.z, fog: fog_of(va.z) },
        ViewV { x: vb.x, y: vb.y, z: vb.z, fog: fog_of(vb.z) },
        ViewV { x: vc.x, y: vc.y, z: vc.z, fog: fog_of(vc.z) },
    ];
    let behind = va.z >= NEAR && vb.z >= NEAR && vc.z >= NEAR;
    let clipped: [ViewV; 4];
    let n: usize;
    if behind {
        clipped = [poly[0], poly[1], poly[2], poly[2]];
        n = 3;
    } else {
        let mut out = [poly[0]; 4];
        let mut cnt = 0usize;
        for i in 0..3 {
            let a = poly[i];
            let b = poly[(i + 1) % 3];
            let ain = a.z >= NEAR;
            let bin = b.z >= NEAR;
            if ain {
                out[cnt] = a;
                cnt += 1;
            }
            if ain != bin {
                let t = (NEAR - a.z) / (b.z - a.z);
                out[cnt] = ViewV {
                    x: a.x + (b.x - a.x) * t,
                    y: a.y + (b.y - a.y) * t,
                    z: NEAR,
                    fog: a.fog + (b.fog - a.fog) * t,
                };
                cnt += 1;
            }
        }
        if cnt < 3 {
            return;
        }
        clipped = out;
        n = cnt;
    }
    let project = |v: &ViewV| -> ScreenV {
        let inv = 1.0 / v.z;
        ScreenV {
            x: w as f32 * 0.5 + v.x * focal * inv,
            y: h as f32 * 0.5 - v.y * focal * inv,
            inv_z: inv,
            fog: v.fog,
        }
    };
    let s0 = project(&clipped[0]);
    for i in 1..n - 1 {
        let s1 = project(&clipped[i]);
        let s2 = project(&clipped[i + 1]);
        raster_screen(s0, s1, s2, tri.color, w, h, fb, depth);
    }
}

#[inline(always)]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

#[allow(clippy::too_many_arguments)]
fn raster_screen(
    v0: ScreenV,
    mut v1: ScreenV,
    mut v2: ScreenV,
    color: u32,
    w: usize,
    h: usize,
    fb: &mut [u32],
    depth: &mut [f32],
) {
    let mut area = edge(v0.x, v0.y, v1.x, v1.y, v2.x, v2.y);
    if area.abs() < 1e-5 {
        return;
    }
    if area < 0.0 {
        std::mem::swap(&mut v1, &mut v2);
        area = -area;
    }
    let min_x = v0.x.min(v1.x).min(v2.x).floor().max(0.0) as i32;
    let max_x = v0.x.max(v1.x).max(v2.x).ceil().min(w as f32 - 1.0) as i32;
    let min_y = v0.y.min(v1.y).min(v2.y).floor().max(0.0) as i32;
    let max_y = v0.y.max(v1.y).max(v2.y).ceil().min(h as f32 - 1.0) as i32;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let inv_area = 1.0 / area;
    let start_x = min_x as f32 + 0.5;
    let start_y = min_y as f32 + 0.5;
    let mut w0_row = edge(v1.x, v1.y, v2.x, v2.y, start_x, start_y) * inv_area;
    let mut w1_row = edge(v2.x, v2.y, v0.x, v0.y, start_x, start_y) * inv_area;
    let mut w2_row = edge(v0.x, v0.y, v1.x, v1.y, start_x, start_y) * inv_area;
    let dw0dx = (v1.y - v2.y) * inv_area;
    let dw0dy = (v2.x - v1.x) * inv_area;
    let dw1dx = (v2.y - v0.y) * inv_area;
    let dw1dy = (v0.x - v2.x) * inv_area;
    let dw2dx = (v0.y - v1.y) * inv_area;
    let dw2dy = (v1.x - v0.x) * inv_area;
    let (iz0, iz1, iz2) = (v0.inv_z, v1.inv_z, v2.inv_z);
    let (f0, f1, f2) = (v0.fog, v1.fog, v2.fog);

    for y in min_y..=max_y {
        let mut w0 = w0_row;
        let mut w1 = w1_row;
        let mut w2 = w2_row;
        let row = y as usize * w;
        for x in min_x..=max_x {
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let inv_z = w0 * iz0 + w1 * iz1 + w2 * iz2;
                let idx = row + x as usize;
                if inv_z > depth[idx] {
                    depth[idx] = inv_z;
                    let fog = (w0 * f0 + w1 * f1 + w2 * f2).clamp(0.0, 1.0);
                    fb[idx] = if fog <= 0.001 {
                        color
                    } else if fog >= 0.999 {
                        FOG_COLOR
                    } else {
                        crate::math::mix_color(color, FOG_COLOR, fog)
                    };
                }
            }
            w0 += dw0dx;
            w1 += dw1dx;
            w2 += dw2dx;
        }
        w0_row += dw0dy;
        w1_row += dw1dy;
        w2_row += dw2dy;
    }
}

// ---------------- HUD 绘制 ----------------
#[inline]
fn blend_px(fb: &mut [u32], w: i32, h: i32, x: i32, y: i32, color: u32, alpha: f32) {
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let idx = (y * w + x) as usize;
    let dst = fb[idx];
    if a >= 0.999 {
        fb[idx] = color;
        return;
    }
    let inv = 1.0 - a;
    let r = (((color >> 16) & 255) as f32 * a + ((dst >> 16) & 255) as f32 * inv) as u32;
    let g = (((color >> 8) & 255) as f32 * a + ((dst >> 8) & 255) as f32 * inv) as u32;
    let b = ((color & 255) as f32 * a + (dst & 255) as f32 * inv) as u32;
    fb[idx] = (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
}

#[allow(clippy::too_many_arguments)]
fn fill_round_rect(
    fb: &mut [u32],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    radius: i32,
    color: u32,
    alpha: f32,
) {
    if alpha <= 0.0 {
        return;
    }
    let r = radius.min(rw / 2).min(rh / 2);
    for yy in y..y + rh {
        for xx in x..x + rw {
            let rx = xx - x;
            let ry = yy - y;
            let mut inside = true;
            let in_corner_x = rx < r || rx >= rw - r;
            let in_corner_y = ry < r || ry >= rh - r;
            if in_corner_x && in_corner_y {
                let ddx = r as f32 - (rx.min(rw - 1 - rx) as f32 + 0.5);
                let ddy = r as f32 - (ry.min(rh - 1 - ry) as f32 + 0.5);
                if ddx * ddx + ddy * ddy > (r as f32) * (r as f32) {
                    inside = false;
                }
            }
            if inside {
                blend_px(fb, w, h, xx, yy, color, alpha);
            }
        }
    }
}

fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        _ => [0u8; 7],
    }
}

fn text_width(s: &str, scale: u32) -> i32 {
    let mut total = 0i32;
    for ch in s.chars() {
        total += if ch == ' ' { 3 } else { 6 } * scale as i32;
    }
    if total > 0 {
        total -= scale as i32;
    }
    total.max(0)
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    fb: &mut [u32],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    s: &str,
    scale: u32,
    color: u32,
    alpha: f32,
    shadow: bool,
) {
    if alpha <= 0.0 || scale == 0 {
        return;
    }
    let sc = scale as i32;
    let draw_pass = |fb: &mut [u32], ox: i32, oy: i32, col: u32, a: f32| {
        let mut px = x;
        for ch in s.chars() {
            let rows = glyph(ch);
            for (ry, row) in rows.iter().enumerate() {
                for col_i in 0..5 {
                    if row & (1 << (4 - col_i)) != 0 {
                        let bx = px + ox + col_i as i32 * sc;
                        let by = y + oy + ry as i32 * sc;
                        for dy in 0..sc {
                            for dx in 0..sc {
                                blend_px(fb, w, h, bx + dx, by + dy, col, a);
                            }
                        }
                    }
                }
            }
            px += if ch == ' ' { 3 * sc } else { 6 * sc };
        }
    };
    if shadow {
        let off = (sc / 2).max(1);
        draw_pass(fb, off, off, 0x000000, alpha * 0.55);
    }
    draw_pass(fb, 0, 0, color, alpha);
}

pub fn save_png(path: &str, width: usize, height: usize, fb: &[u32]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("创建文件失败: {e}"))?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| format!("PNG 写入失败: {e}"))?;
    let mut data = Vec::with_capacity(width * height * 4);
    for &px in fb {
        data.push(((px >> 16) & 255) as u8);
        data.push(((px >> 8) & 255) as u8);
        data.push((px & 255) as u8);
        data.push(255);
    }
    writer.write_image_data(&data).map_err(|e| format!("PNG 写入失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Controls, DEFAULT_SEED};

    #[test]
    fn renders_campus_tank_and_explosion() {
        let mut w = World::new(DEFAULT_SEED);
        let (width, height) = (384usize, 240usize);
        let mut r = Renderer::new(width, height, &mut w);
        let cam = Camera::look_at(
            Vec3::new(0.0, 4.9, 13.8),
            Vec3::new(0.0, 1.6, -2.0),
            60.0,
            width as f32 / height as f32,
        );
        let hud = HudState {
            speed_kmh: 0,
            shells: 0,
            walls_broken: 0,
            cooldown: 0.0,
            help_alpha: 0.0,
            hit_blocks: 0,
            hit_alpha: 0.0,
        };
        r.render(&mut w, &cam, 0.0, &hud);
        let mut distinct = std::collections::HashSet::new();
        for &px in &r.fb {
            distinct.insert(px);
        }
        assert!(distinct.len() > 200, "distinct = {}", distinct.len());
        // 屏幕中央偏上应当有建筑（非天空色）
        let center = r.fb[(height / 2) * width + width / 2];
        assert_ne!(center, FOG_COLOR);
        // 爆炸后画面应当明显变化（墙破 + 碎片）
        let before = r.fb.clone();
        w.update(1.0 / 60.0, Controls { fire: true, ..Default::default() });
        for _ in 0..40 {
            w.update(1.0 / 60.0, Controls::default());
        }
        r.render(&mut w, &cam, 1.0, &hud);
        let changed = before.iter().zip(r.fb.iter()).filter(|(a, b)| a != b).count();
        assert!(changed > 200, "render should change after explosion: {changed}");
    }

    #[test]
    fn dynamic_buffers_do_not_grow_unbounded() {
        let mut w = World::new(DEFAULT_SEED);
        let (width, height) = (192usize, 128usize);
        let mut r = Renderer::new(width, height, &mut w);
        let cam = Camera::look_at(
            Vec3::new(2.1, 4.4, 13.4),
            Vec3::new(0.5, 1.65, 0.8),
            60.0,
            width as f32 / height as f32,
        );
        let hud = HudState {
            speed_kmh: 0,
            shells: 0,
            walls_broken: 0,
            cooldown: 0.0,
            help_alpha: 0.0,
            hit_blocks: 0,
            hit_alpha: 0.0,
        };
        r.render(&mut w, &cam, 0.0, &hud);
        let tank_len = r.tank_tris.len();
        assert!(tank_len > 0);
        for i in 0..90 {
            w.update(
                1.0 / 60.0,
                Controls { fire: i == 0 || i == 60, ..Default::default() },
            );
            r.render(&mut w, &cam, i as f32 / 60.0, &hud);
            assert_eq!(r.tank_tris.len(), tank_len, "tank tris must not accumulate");
            assert!(r.fx_tris.len() < 40_000, "fx tris = {}", r.fx_tris.len());
        }
    }
}
