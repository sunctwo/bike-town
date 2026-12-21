//! 纯 Rust 软件 3D 渲染器：天空/地面逐像素光线求值 + 三角形光栅化 + z-buffer + 雾 + 阴影 + HUD。
//! 不依赖任何 GPU / WebGL / Three.js。

use crate::math::{mix_color, scale_color, smoothstep, Vec3};
use crate::scene::{
    build_bike, build_town, Chunk, ShadowMap, Tri, DASH_COLOR, FOG_COLOR, FOG_END, FOG_START,
    GRASS_COLOR, ROAD_COLOR, SKY_HORIZON, SKY_TOP, SUN_OX, SUN_OZ,
};
use crate::world::{World, HALF, PITCH, ROAD, WALL};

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
        Self {
            eye,
            forward,
            right,
            up,
            tan_half,
            aspect,
        }
    }

    #[inline]
    pub fn to_view(&self, p: Vec3) -> Vec3 {
        let d = p - self.eye;
        Vec3::new(d.dot(self.right), d.dot(self.up), d.dot(self.forward))
    }
}

pub struct HudState {
    pub speed_kmh: u32,
    pub odo_m: u32,
    pub on_road: bool,
    pub help_alpha: f32,
    pub crash_alpha: f32,
}

pub struct Renderer {
    pub width: usize,
    pub height: usize,
    pub fb: Vec<u32>,
    depth: Vec<f32>,
    shadow: ShadowMap,
    chunks: Vec<Chunk>,
    bike_tris: Vec<Tri>,
    sky_lut: Vec<u32>,
}

impl Renderer {
    pub fn new(width: usize, height: usize, world: &World) -> Self {
        let width = width.max(16);
        let height = height.max(16);
        let chunks = build_town(world);
        let shadow = ShadowMap::build(world);
        let mut sky_lut = Vec::with_capacity(64);
        for i in 0..64 {
            let t = i as f32 / 63.0;
            sky_lut.push(mix_color(SKY_HORIZON, SKY_TOP, t.powf(0.75)));
        }
        Self {
            width,
            height,
            fb: vec![0; width * height],
            depth: vec![0.0; width * height],
            shadow,
            chunks,
            bike_tris: Vec::with_capacity(2048),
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

    pub fn render(&mut self, world: &World, cam: &Camera, now: f32, hud: &HudState) {
        self.draw_sky_ground(world, cam);

        let w = self.width;
        let h = self.height;
        let focal = 0.5 * h as f32 / cam.tan_half;
        let tan_x = cam.tan_half * cam.aspect;
        let tan_y = cam.tan_half;

        // 静态小镇
        {
            let Renderer { fb, depth, chunks, .. } = self;
            for chunk in chunks.iter() {
                let c = cam.to_view(chunk.center);
                let r = chunk.radius;
                if c.z + r < NEAR || c.z - r > FOG_END {
                    continue;
                }
                let zc = (c.z + r).max(0.0);
                if c.x.abs() - r > zc * tan_x {
                    continue;
                }
                if c.y.abs() - r > zc * tan_y * 1.2 {
                    continue;
                }
                for tri in &chunk.tris {
                    raster_tri(tri, cam, w, h, focal, fb, depth);
                }
            }
        }

        // 自行车 + 小孩（每帧动态构建）
        build_bike(world, now, &mut self.bike_tris);
        {
            let Renderer { fb, depth, bike_tris, .. } = self;
            for tri in bike_tris.iter() {
                raster_tri(tri, cam, w, h, focal, fb, depth);
            }
        }

        self.draw_hud(hud);
    }

    // ---------------- 天空 + 地面 ----------------
    fn draw_sky_ground(&mut self, world: &World, cam: &Camera) {
        let w = self.width;
        let h = self.height;
        let tan_x = cam.tan_half * cam.aspect;
        let p = &world.player;
        let eye = cam.eye;
        let shadow = &self.shadow;
        let lut = &self.sky_lut;

        // 自行车动态影子参数
        let (bsx, bsz) = (
            p.x + (-SUN_OX) * 0.55,
            p.z + (-SUN_OZ) * 0.55,
        );
        let (sin_h, cos_h) = p.heading.sin_cos();
        let fwd_x = sin_h;
        let fwd_z = -cos_h;
        let right_x = cos_h;
        let right_z = sin_h;

        // 相机无 roll：同一屏幕行的地面深度相同、天空/地面整行一致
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
                // 整行天空：按仰角做渐变
                let len = (bx * bx + by * by + bz * bz).sqrt().max(1e-6);
                let el = (by / len).clamp(0.0, 1.0);
                let t = (el * 1.55).clamp(0.0, 1.0);
                let col = lut[(t * 63.0) as usize];
                self.fb[row..row + w].fill(col);
                self.depth[row..row + w].fill(0.0);
                continue;
            }

            // 地面：本行所有像素的视线与 y=0 平面交于同一深度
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

                // 静态阴影（房屋/树/灯/灌木/围栏）
                let map_sh = shadow.sample(wx, wz);
                // 自行车 + 骑手投影
                let ddx = wx - bsx;
                let ddz = wz - bsz;
                let along = ddx * fwd_x + ddz * fwd_z;
                let across = ddx * right_x + ddz * right_z;
                let e = along * along * 1.384 + across * across * 9.766;
                let bsh = if e < 1.0 {
                    ((1.0 - e) * 1.6).min(1.0)
                } else {
                    0.0
                };
                // 车轮接地点的小接触阴影
                let cdx = wx - p.x;
                let cdz = wz - p.z;
                let c2 = cdx * cdx + cdz * cdz;
                let csh = if c2 < 0.65 {
                    (1.0 - c2 / 0.65) * 0.55
                } else {
                    0.0
                };
                let darken = 1.0 - 0.42 * map_sh - 0.24 * bsh - 0.18 * csh;
                if darken < 0.995 {
                    col = scale_color(col, darken.max(0.32));
                }
                if has_fog {
                    let r = (((col >> 16) & 255) as f32 * fog_inv + fog_r * fog_w).min(255.0) as u32;
                    let g = (((col >> 8) & 255) as f32 * fog_inv + fog_g * fog_w).min(255.0) as u32;
                    let b = ((col & 255) as f32 * fog_inv + fog_b * fog_w).min(255.0) as u32;
                    col = (r << 16) | (g << 8) | b;
                }
                fb_row[x] = col;
                dep_row[x] = inv_t;
                wx += step_x;
                wz += step_z;
            }
        }
    }

    // ---------------- HUD ----------------
    fn draw_hud(&mut self, hud: &HudState) {
        let w = self.width as i32;
        let h = self.height as i32;
        let fb = &mut self.fb;

        // 标题卡
        fill_round_rect(fb, w, h, 16, 16, 250, 84, 14, 0x141e2d, 0.55);
        draw_text(fb, w, h, 31, 26, "BIKE TOWN", 4, 0xffffff, 1.0, true);
        draw_text(fb, w, h, 33, 66, "RUST - SOFTWARE 3D", 2, 0xffffff, 0.82, false);

        // 速度表（右下）
        let sw = 136;
        let sh_ = 108;
        let sx = w - 16 - sw;
        let sy = h - 16 - sh_;
        fill_round_rect(fb, w, h, sx, sy, sw, sh_, 14, 0x141e2d, 0.55);
        let spd_s = hud.speed_kmh.to_string();
        let spd_scale = if spd_s.len() >= 3 { 4 } else { 5 };
        let spd_w = text_width(&spd_s, spd_scale);
        draw_text(
            fb,
            w,
            h,
            sx + sw - 16 - spd_w,
            sy + 10,
            &spd_s,
            spd_scale,
            0xffffff,
            1.0,
            true,
        );
        let unit = "KM/H";
        let unit_w = text_width(unit, 2);
        draw_text(fb, w, h, sx + sw - 16 - unit_w, sy + 58, unit, 2, 0xffffff, 0.82, false);
        let odo_s = format!("RIDE {} M", hud.odo_m);
        let odo_w = text_width(&odo_s, 1);
        draw_text(fb, w, h, sx + sw - 16 - odo_w, sy + 84, &odo_s, 1, 0xffffff, 0.82, false);

        // 路面状态（左下）
        let (label, accent) = if hud.on_road {
            ("ASPHALT", 0x9fb4c6u32)
        } else {
            ("GRASS - SLOW", 0x8fc06a)
        };
        let tw = text_width(label, 2);
        let st_w = tw + 48;
        let st_h = 40;
        let stx = 16;
        let sty = h - 16 - st_h;
        fill_round_rect(fb, w, h, stx, sty, st_w, st_h, 14, 0x141e2d, 0.55);
        fill_round_rect(fb, w, h, stx + 12, sty + 12, 10, 16, 4, accent, 0.95);
        draw_text(fb, w, h, stx + 30, sty + 13, label, 2, 0xffffff, 0.95, false);

        // 帮助卡
        if hud.help_alpha > 0.01 {
            let a = hud.help_alpha.clamp(0.0, 1.0);
            let lines = [
                "W / UP: PEDAL    S / DOWN: BRAKE",
                "A D / ARROWS: STEER    R: RESET",
                "FAST ON ASPHALT - SLOW ON GRASS",
            ];
            let line_w = text_width(lines[0], 2).max(text_width(lines[1], 2)).max(text_width(lines[2], 2));
            let pw = (line_w + 48) as i32;
            let ph = 96;
            let px = (w - pw) / 2;
            let py = (h - ph - 72).max(12); // 靠下方居中，避免挡住骑手
            fill_round_rect(fb, w, h, px, py, pw, ph, 16, 0x141e2d, 0.55 * a);
            for (i, line) in lines.iter().enumerate() {
                let lw = text_width(line, 2) as i32;
                let lx = (w - lw) / 2;
                let ly = py + 16 + i as i32 * 24;
                draw_text(fb, w, h, lx, ly, line, 2, 0xffffff, a, false);
            }
        }

        // 碰撞提示
        if hud.crash_alpha > 0.01 {
            let a = hud.crash_alpha.clamp(0.0, 1.0);
            let msg = "CRASH! RIDE CAREFULLY";
            let scale = 3;
            let tw = text_width(msg, scale) as i32;
            let tx = (w - tw) / 2;
            let ty = (h as f32 * 0.18) as i32;
            draw_text(fb, w, h, tx, ty, msg, scale, 0xffffff, a, true);
        }
    }
}

// ---------------- 地面颜色 ----------------
#[inline]
fn hash_cell(ix: i32, iz: i32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(0x27d4_eb2d)
        ^ (iz as u32).wrapping_mul(0x1656_67b1)
        ^ 0x9e37_79b9;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn ground_albedo(wx: f32, wz: f32) -> u32 {
    let half = ROAD * 0.5;
    let lx_near = ((wx + HALF) / PITCH + 0.5).floor() * PITCH - HALF;
    let lz_near = ((wz + HALF) / PITCH + 0.5).floor() * PITCH - HALF;
    let dx = (wx - lx_near).abs();
    let dz = (wz - lz_near).abs();
    let on_v = dx < half && wz.abs() <= WALL;
    let on_h = dz < half && wx.abs() <= WALL;

    if on_v || on_h {
        let mut col = ROAD_COLOR;
        // 道路中线虚线：每 6m 一段、长 1.8m、宽 0.26m；交叉口内部不画，避免出现十字
        let mut dash = false;
        if on_v && dx < 0.13 && dz >= half && wz.abs() <= WALL - 2.5 {
            let p = ((wz + 90.5) / 6.0).round() * 6.0 - 90.5;
            if (wz - p).abs() < 0.9 {
                dash = true;
            }
        }
        if !dash && on_h && dz < 0.13 && dx >= half && wx.abs() <= WALL - 2.5 {
            let p = ((wx + 90.5) / 6.0).round() * 6.0 - 90.5;
            if (wx - p).abs() < 0.9 {
                dash = true;
            }
        }
        if dash {
            col = DASH_COLOR;
        }
        col
    } else {
        // 草地：大块轻微明暗变化
        let f = 0.955 + 0.07 * hash_cell((wx * 0.3).floor() as i32, (wz * 0.3).floor() as i32);
        scale_color(GRASS_COLOR, f)
    }
}

// ---------------- 三角形光栅化 ----------------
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
    // 背面剔除（按世界空间法线与视线）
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

    // 重心坐标权重（w0 对应 v0）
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
                        mix_color(color, FOG_COLOR, fog)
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
                // 角像素中心到圆角圆心的距离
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

/// 5x7 点阵字库（仅大写字母、数字与少量标点，避免嵌入字体文件）。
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
        total -= scale as i32; // 去掉最后一个字符右侧间距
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

// ---------------- PNG 导出（无窗口截图） ----------------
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
    use crate::world::DEFAULT_SEED;

    #[test]
    fn renders_sky_ground_and_town() {
        let world = World::new(DEFAULT_SEED);
        let (width, height) = (384usize, 240usize);
        let mut r = Renderer::new(width, height, &world);
        let cam = Camera::look_at(
            Vec3::new(18.0, 2.5, 23.2),
            Vec3::new(18.0, 1.0, 18.0),
            62.0,
            width as f32 / height as f32,
        );
        let hud = HudState {
            speed_kmh: 0,
            odo_m: 0,
            on_road: true,
            help_alpha: 0.0,
            crash_alpha: 0.0,
        };
        r.render(&world, &cam, 0.0, &hud);

        let mut distinct = std::collections::HashSet::new();
        for &px in &r.fb {
            distinct.insert(px);
        }
        assert!(distinct.len() > 100, "distinct colors = {}", distinct.len());

        // 顶部中央应为天空（偏蓝），底部中央应为柏油路（灰）
        let top = r.fb[width / 2];
        let bottom = r.fb[(height - 1) * width + width / 2];
        let (tr, tg, tb) = ((top >> 16) & 255, (top >> 8) & 255, top & 255);
        assert!(tb > tr && tb > tg, "top should be sky, got {:06x}", top);
        let (br, bg, bb) = ((bottom >> 16) & 255, (bottom >> 8) & 255, bottom & 255);
        assert!(
            (br as i32 - bg as i32).abs() < 12 && (bg as i32 - bb as i32).abs() < 12 && br > 100,
            "bottom should be asphalt, got {:06x}",
            bottom
        );

        // 场景里应有草地（绿）与车/屋顶（红）
        let mut green = 0;
        let mut red = 0;
        for &px in &r.fb {
            let rr = (px >> 16) & 255;
            let gg = (px >> 8) & 255;
            let b = px & 255;
            if gg > rr + 20 && gg > b + 20 {
                green += 1;
            }
            if rr > gg + 40 && rr > b + 40 {
                red += 1;
            }
        }
        assert!(green > 500, "green pixels = {green}");
        assert!(red > 20, "red pixels = {red}");
    }
}
