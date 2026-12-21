//! 纯 Rust 软件 3D 渲染器（无 Three.js / 无 WebGL / 无 GPU）：
//! 天空+校园地面逐行/逐像素求值、三角形光栅化、z-buffer、雾、可重建阴影贴图、点阵字 HUD。

use crate::math::{mix_color, smoothstep, Vec3};
use crate::scene::{
    build_building, build_fx, build_props, build_rubble, build_tank, build_vehicles, Chunk,
    ShadowMap, Tri, FOG_COLOR, FOG_END, FOG_START, GRASS_COLOR, GRASS_FIELD, LINE_COLOR,
    PATH_COLOR, PATH_LINE, SKY_HORIZON, SKY_TOP, SUN_OX, SUN_OZ, TRACK_COLOR, TRACK_CX, TRACK_CZ,
    TRACK_HALF_LEN, TRACK_INNER, TRACK_OUTER,
};
use crate::world::{World, CAMPUS_HALF, DECAL_HALF, DECAL_N};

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

pub struct MinimapRect {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
    /// 完好度 0..1（1 为完好建筑，0 为彻底摧毁）
    pub intact: f32,
}

pub struct MinimapData {
    pub rects: Vec<MinimapRect>,
    pub props: Vec<(f32, f32)>,
    pub vehicles: Vec<(f32, f32, bool)>,
    pub tank_x: f32,
    pub tank_z: f32,
    pub heading: f32,
    pub turret: f32,
}

pub struct HudState {
    pub speed_kmh: u32,
    pub shells: u32,
    pub walls_broken: u32,
    pub cooldown: f32,
    pub help_alpha: f32,
    pub hit_blocks: u32,
    pub hit_alpha: f32,
    pub camera_label: &'static str,
    pub gunner: bool,
    pub shell_label: &'static str,
    pub shell_ap: bool,
    pub mg_cd: f32,
    pub minimap_on: bool,
    pub paused: bool,
    pub objective_title: String,
    pub objective_hint: String,
    pub objective_progress: u32,
    pub objective_target: u32,
    pub objective_index: usize,
    pub objective_count: usize,
    pub score: u32,
    pub done_count: usize,
    pub toast: String,
    pub toast_alpha: f32,
    pub all_done: bool,
    pub props_destroyed: u32,
    pub vehicles_destroyed: u32,
    pub ap_pierces: u32,
    pub minimap: Option<MinimapData>,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            speed_kmh: 0,
            shells: 0,
            walls_broken: 0,
            cooldown: 0.0,
            help_alpha: 0.0,
            hit_blocks: 0,
            hit_alpha: 0.0,
            camera_label: "CHASE",
            gunner: false,
            shell_label: "HE",
            shell_ap: false,
            mg_cd: 0.0,
            minimap_on: false,
            paused: false,
            objective_title: String::new(),
            objective_hint: String::new(),
            objective_progress: 0,
            objective_target: 1,
            objective_index: 0,
            objective_count: 6,
            score: 0,
            done_count: 0,
            toast: String::new(),
            toast_alpha: 0.0,
            all_done: false,
            props_destroyed: 0,
            vehicles_destroyed: 0,
            ap_pierces: 0,
            minimap: None,
        }
    }
}

/// 4 个 sRGB 像素的整数平均（各通道先右移 2 位避免跨通道进位）。
#[inline]
fn avg4(a: u32, b: u32, c: u32, d: u32) -> u32 {
    ((a >> 2) & 0x3F3F3F)
        + ((b >> 2) & 0x3F3F3F)
        + ((c >> 2) & 0x3F3F3F)
        + ((d >> 2) & 0x3F3F3F)
}

pub struct Renderer {
    /// 输出尺寸（HUD 也按这个分辨率绘制，保持点阵字锐利）
    pub width: usize,
    pub height: usize,
    /// 超采样倍数：内部按 width*ss × height*ss 渲染，再盒式降采样
    pub ss: usize,
    iw: usize,
    ih: usize,
    /// 输出帧缓冲（最终画面）
    pub fb: Vec<u32>,
    /// 天空+地面背景（按输出分辨率绘制，地面用解析覆盖率抗锯齿）
    bg_fb: Vec<u32>,
    /// 3D 几何/坦克/特效（按超采样内部尺寸绘制，仅覆盖处有效）
    geo_fb: Vec<u32>,
    depth: Vec<f32>,
    shadow: ShadowMap,
    prop_chunks: Vec<Chunk>,
    vehicle_chunks: Vec<Chunk>,
    rubble_chunk: Option<Chunk>,
    building_chunks: Vec<Option<Chunk>>,
    tank_tris: Vec<Tri>,
    fx_tris: Vec<Tri>,
    sky_lut: Vec<u32>,
}

impl Renderer {
    pub fn with_ss(width: usize, height: usize, ss: usize, world: &mut World) -> Self {
        let width = width.max(16);
        let height = height.max(16);
        let ss = ss.clamp(1, 4);
        let (iw, ih) = (width * ss, height * ss);
        let prop_chunks = build_props(world);
        let vehicle_chunks = build_vehicles(world);
        let rubble_chunk = build_rubble(world);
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
            ss,
            iw,
            ih,
            fb: vec![0; width * height],
            bg_fb: vec![0; width * height],
            geo_fb: vec![0; iw * ih],
            depth: vec![0.0; iw * ih],
            shadow,
            prop_chunks,
            vehicle_chunks,
            rubble_chunk,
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
        self.iw = width * self.ss;
        self.ih = height * self.ss;
        self.fb.resize(width * height, 0);
        self.bg_fb.resize(width * height, 0);
        self.geo_fb.resize(self.iw * self.ih, 0);
        self.depth.resize(self.iw * self.ih, 0.0);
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
        if world.props_dirty {
            self.prop_chunks = build_props(world);
            world.props_dirty = false;
        }
        if world.vehicles_dirty {
            self.vehicle_chunks = build_vehicles(world);
            world.vehicles_dirty = false;
        }
        if world.rubble_dirty {
            self.rubble_chunk = build_rubble(world);
            world.rubble_dirty = false;
        }

        self.draw_sky_ground(world, cam);

        // 3D 几何按超采样分辨率绘制：深度清零，被覆盖的子采样点 depth > 0
        self.depth.fill(0.0);
        let w = self.iw;
        let h = self.ih;
        let focal = 0.5 * h as f32 / cam.tan_half;
        let tan_x = cam.tan_half * cam.aspect;
        let tan_y = cam.tan_half;

        // 静态场景（道具 + 车辆 + 瓦砾 + 建筑）
        {
            let Renderer {
                geo_fb: fb,
                depth,
                prop_chunks,
                vehicle_chunks,
                rubble_chunk,
                building_chunks,
                ..
            } = self;
            let dynamic_chunks = [rubble_chunk.as_ref()].into_iter().flatten();
            for chunk in prop_chunks
                .iter()
                .chain(vehicle_chunks.iter())
                .chain(dynamic_chunks)
                .chain(building_chunks.iter().filter_map(|c| c.as_ref()))
            {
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
            let Renderer { geo_fb: fb, depth, tank_tris, .. } = self;
            for tri in tank_tris.iter() {
                raster_tri(tri, cam, w, h, focal, fb, depth);
            }
        }
        // 炮弹 + 爆炸/烟/火星/碎片
        build_fx(world, &mut self.fx_tris);
        {
            let Renderer { geo_fb: fb, depth, fx_tris, .. } = self;
            for tri in fx_tris.iter() {
                raster_tri(tri, cam, w, h, focal, fb, depth);
            }
        }

        // 合成：几何（超采样）+ 背景（1x，已解析抗锯齿）→ 输出缓冲，再画 HUD
        self.composite();
        self.draw_hud(hud);
    }

    /// 合成：每个输出像素的 ss×ss 个子采样点，几何覆盖处取几何颜色，否则取 1x 背景色，再平均。
    fn composite(&mut self) {
        let (w, h, ss) = (self.width, self.height, self.ss);
        let fb = &mut self.fb;
        if ss == 1 {
            for i in 0..w * h {
                fb[i] = if self.depth[i] > 0.0 { self.geo_fb[i] } else { self.bg_fb[i] };
            }
            return;
        }
        if ss == 2 {
            let iw = self.iw;
            for y in 0..h {
                let d0 = 2 * y * iw;
                let d1 = d0 + iw;
                for x in 0..w {
                    let (i0, i1, i2, i3) = (d0 + 2 * x, d0 + 2 * x + 1, d1 + 2 * x, d1 + 2 * x + 1);
                    let (z0, z1, z2, z3) =
                        (self.depth[i0], self.depth[i1], self.depth[i2], self.depth[i3]);
                    let bg = self.bg_fb[y * w + x];
                    if z0 <= 0.0 && z1 <= 0.0 && z2 <= 0.0 && z3 <= 0.0 {
                        fb[y * w + x] = bg;
                        continue;
                    }
                    let c0 = if z0 > 0.0 { self.geo_fb[i0] } else { bg };
                    let c1 = if z1 > 0.0 { self.geo_fb[i1] } else { bg };
                    let c2 = if z2 > 0.0 { self.geo_fb[i2] } else { bg };
                    let c3 = if z3 > 0.0 { self.geo_fb[i3] } else { bg };
                    fb[y * w + x] = avg4(c0, c1, c2, c3);
                }
            }
            return;
        }
        let iw = self.iw;
        let n = (ss * ss) as u32;
        let half = n / 2;
        for y in 0..h {
            for x in 0..w {
                let bg = self.bg_fb[y * w + x];
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for sy in 0..ss {
                    let row = (y * ss + sy) * iw + x * ss;
                    for sx in 0..ss {
                        let p = if self.depth[row + sx] > 0.0 { self.geo_fb[row + sx] } else { bg };
                        r += (p >> 16) & 255;
                        g += (p >> 8) & 255;
                        b += p & 255;
                    }
                }
                fb[y * w + x] =
                    (((r + half) / n) << 16) | (((g + half) / n) << 8) | ((b + half) / n);
            }
        }
    }

    fn draw_sky_ground(&mut self, world: &World, cam: &Camera) {
        let w = self.width;
        let h = self.height;
        let tan_x = cam.tan_half * cam.aspect;
        let eye = cam.eye;
        let shadow = &self.shadow;
        let lut = &self.sky_lut;
        let decals = &world.decals;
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
                self.bg_fb[row..row + w].fill(col);
                continue;
            }

            let t = -eye.y / by;
            if t <= 0.0 || t >= FOG_END {
                self.bg_fb[row..row + w].fill(FOG_COLOR);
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
            // 该行像素在地面上的世界尺寸：用于地面着色解析抗锯齿
            let fp = (step_x * step_x + step_z * step_z).sqrt().max(1e-4);
            let inv_fp = 1.0 / fp;
            let mut wx = wx0;
            let mut wz = wz0;
            let fb_row = &mut self.bg_fb[row..row + w];

            for x in 0..w {
                let mut col = ground_albedo_aa(wx, wz, fp, inv_fp, decals);

                // 静态阴影贴图采样（未受阴影时跳过浮点换算）
                let six = ((wx + sh_half) * sh_scale) as i32;
                let siy = ((wz + sh_half) * sh_scale) as i32;
                let sh = if six >= 0 && siy >= 0 && six < sh_n && siy < sh_n {
                    sh_data[siy as usize * sh_n as usize + six as usize]
                } else {
                    0
                };
                let mut darken = 1.0;
                if sh != 0 {
                    darken = 1.0 - 0.42 * (sh as f32 * (1.0 / 255.0));
                }

                // 坦克的动态投影（只在其附近计算，用乘法代替 powi）
                let ddx = wx - bsx;
                let ddz = wz - bsz;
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
        fill_round_rect(fb, w, h, 16, 16, 306, 72, 14, 0x141e2d, 0.58);
        draw_text(fb, w, h, 30, 24, "TANK SCHOOL", 4, 0xffffff, 1.0, true);
        draw_text(fb, w, h, 32, 62, "PRO - CAMPUS DEMOLITION", 2, 0xffd27a, 0.92, false);

        // 目标面板（左上，标题下方）
        let ox = 16;
        let oy = 96;
        let ow = 306;
        let oh = 116;
        fill_round_rect(fb, w, h, ox, oy, ow, oh, 14, 0x141e2d, 0.58);
        if hud.all_done {
            draw_text(fb, w, h, ox + 14, oy + 10, "MISSION COMPLETE", 2, 0x9adf7a, 1.0, false);
            draw_text(fb, w, h, ox + 14, oy + 40, "CAMPUS DEMOLISHED", 2, 0xffffff, 0.95, false);
            draw_text(fb, w, h, ox + 14, oy + 70, &format!("SCORE {}", hud.score), 2, 0xffd27a, 0.95, false);
            draw_text(fb, w, h, ox + 14, oy + 94, "ALL 6 OBJECTIVES CLEAR", 1, 0xffffff, 0.82, false);
        } else {
            let idx = (hud.objective_index + 1).min(hud.objective_count);
            draw_text(
                fb, w, h, ox + 14, oy + 9,
                &format!("OBJECTIVE {}/{}", idx, hud.objective_count),
                1, 0xffd27a, 0.95, false,
            );
            let score_s = format!("SCORE {}", hud.score);
            let sw = text_width(&score_s, 1);
            draw_text(fb, w, h, ox + ow - 14 - sw, oy + 9, &score_s, 1, 0xffffff, 0.85, false);
            draw_text(fb, w, h, ox + 14, oy + 26, &hud.objective_title, 2, 0xffffff, 0.98, false);
            draw_text(fb, w, h, ox + 14, oy + 50, &hud.objective_hint, 1, 0xc8d2dc, 0.95, false);
            let target = hud.objective_target.max(1);
            let frac = (hud.objective_progress as f32 / target as f32).clamp(0.0, 1.0);
            draw_progress_bar(fb, w, h, ox + 14, oy + 70, ow - 28, 12, frac, 0xffb45e, 0x2a3646, 0.95);
            let prog_s = format!("{} / {}", hud.objective_progress, target);
            draw_text(fb, w, h, ox + 14, oy + 90, &prog_s, 1, 0xffffff, 0.9, false);
            let done_s = format!("DONE {}/{}", hud.done_count, hud.objective_count);
            let dw = text_width(&done_s, 1);
            draw_text(fb, w, h, ox + ow - 14 - dw, oy + 90, &done_s, 1, 0x9adf7a, 0.9, false);
        }

        // 小地图（右上角，M 开关）
        if hud.minimap_on {
            if let Some(mm) = &hud.minimap {
                draw_minimap(fb, w, h, mm, w - 16 - 168, 16, 168);
            }
        }

        // 准星（炮瞄模式）
        if hud.gunner {
            let cx = w / 2;
            let cy = h / 2;
            let col = 0xeaf6ff;
            let a = 0.9;
            for d in -26i32..=26 {
                if d.abs() > 6 {
                    blend_px(fb, w, h, cx + d, cy, col, a);
                    blend_px(fb, w, h, cx, cy + d, col, a);
                }
            }
            for d in 10i32..=16 {
                blend_px(fb, w, h, cx + d, cy + d, col, 0.5);
                blend_px(fb, w, h, cx + d, cy - d, col, 0.5);
                blend_px(fb, w, h, cx - d, cy + d, col, 0.5);
                blend_px(fb, w, h, cx - d, cy - d, col, 0.5);
            }
            blend_px(fb, w, h, cx, cy, 0xff5a3c, 1.0);
            let label_s = "GUNNER SIGHT 1.0X";
            let lw = text_width(label_s, 1);
            draw_text(fb, w, h, cx - lw / 2, cy + 42, label_s, 1, col, 0.75, false);
        }

        // 速度 / 武器 / 相机（右下角）
        let sw = 172;
        let sh_ = 132;
        let sx = w - 16 - sw;
        let sy = h - 16 - sh_;
        fill_round_rect(fb, w, h, sx, sy, sw, sh_, 14, 0x141e2d, 0.6);
        let spd_s = hud.speed_kmh.to_string();
        let spd_scale = if spd_s.len() >= 3 { 4 } else { 5 };
        let spd_w = text_width(&spd_s, spd_scale);
        draw_text(fb, w, h, sx + sw - 14 - spd_w, sy + 6, &spd_s, spd_scale, 0xffffff, 1.0, true);
        let unit = "KM/H";
        let unit_w = text_width(unit, 2);
        draw_text(fb, w, h, sx + sw - 14 - unit_w, sy + 44, unit, 2, 0xffffff, 0.82, false);
        let shell_col = if hud.shell_ap { 0xffb45e } else { 0x9adf7a };
        let shell_s = format!("SHELL {}", hud.shell_label);
        draw_text(fb, w, h, sx + 14, sy + 68, &shell_s, 1, shell_col, 0.98, false);
        let shells_s = format!("FIRED {}", hud.shells);
        let shw = text_width(&shells_s, 1);
        draw_text(fb, w, h, sx + sw - 14 - shw, sy + 68, &shells_s, 1, 0xffffff, 0.75, false);
        let ready = if hud.cooldown <= 0.001 {
            ("CANNON READY", 0x9adf7a)
        } else {
            ("RELOADING", 0xd0d0d0)
        };
        draw_text(fb, w, h, sx + 14, sy + 84, ready.0, 1, ready.1, 0.95, false);
        let mg = if hud.mg_cd <= 0.001 { ("MG READY", 0x9adf7a) } else { ("MG FIRING", 0xffb45e) };
        let mgw = text_width(mg.0, 1);
        draw_text(fb, w, h, sx + sw - 14 - mgw, sy + 84, mg.0, 1, mg.1, 0.9, false);
        let cam_s = format!("CAM {}", hud.camera_label);
        draw_text(fb, w, h, sx + 14, sy + 102, &cam_s, 1, 0x9fc6e8, 0.9, false);
        let map_s = if hud.minimap_on { "MAP ON" } else { "MAP OFF" };
        let mw = text_width(map_s, 1);
        draw_text(fb, w, h, sx + sw - 14 - mw, sy + 102, map_s, 1, 0x9fc6e8, 0.8, false);
        draw_text(fb, w, h, sx + 14, sy + 117, "C CAM  M MAP  ESC PAUSE", 1, 0xffffff, 0.55, false);

        // 破坏计数（强调永久，左下角）
        let line1 = format!("WALLS BROKEN {}", hud.walls_broken);
        let line2 = "PERMANENT - NO REPAIR";
        let line3 = format!(
            "PROPS {}  VEHICLES {}  AP {}",
            hud.props_destroyed, hud.vehicles_destroyed, hud.ap_pierces
        );
        let tw = text_width(&line1, 2).max(text_width(line2, 1)).max(text_width(&line3, 1));
        let dw = tw + 58;
        let dh = 86;
        let dx = 16;
        let dy = h - 16 - dh;
        fill_round_rect(fb, w, h, dx, dy, dw, dh, 14, 0x141e2d, 0.6);
        fill_round_rect(fb, w, h, dx + 12, dy + 13, 10, 16, 4, 0xffb45e, 0.95);
        draw_text(fb, w, h, dx + 30, dy + 10, &line1, 2, 0xffffff, 0.95, false);
        draw_text(fb, w, h, dx + 30, dy + 38, line2, 1, 0xffb45e, 0.9, false);
        draw_text(fb, w, h, dx + 30, dy + 58, &line3, 1, 0xc8d2dc, 0.9, false);

        // 操作帮助（居中，带淡出）
        if hud.help_alpha > 0.01 {
            let a = hud.help_alpha.clamp(0.0, 1.0);
            let lines = [
                "W/S DRIVE  A/D TURN  Q/E TURRET",
                "SPACE FIRE  1/2/TAB SHELL  F MG",
                "C CAMERA  M MAP  R TANK  ESC PAUSE",
            ];
            let lw = text_width(lines[0], 2).max(text_width(lines[1], 2)).max(text_width(lines[2], 2));
            let pw = (lw + 44) as i32;
            let ph = 92;
            let px = (w - pw) / 2;
            let py = 222.min((h - ph - 110).max(110));
            fill_round_rect(fb, w, h, px, py, pw, ph, 16, 0x141e2d, 0.6 * a);
            for (i, line) in lines.iter().enumerate() {
                let ltw = text_width(line, 2) as i32;
                let lx = (w - ltw) / 2;
                let ly = py + 15 + i as i32 * 23;
                draw_text(fb, w, h, lx, ly, line, 2, 0xffffff, a, false);
            }
        }

        // 目标完成提示 / 结算横幅
        if hud.toast_alpha > 0.01 && !hud.toast.is_empty() {
            let a = hud.toast_alpha.clamp(0.0, 1.0);
            let scale = if hud.all_done { 3 } else { 2 };
            let tw = text_width(&hud.toast, scale) as i32;
            let tx = (w - tw) / 2;
            let ty = if hud.all_done { (h as f32 * 0.36) as i32 } else { 136 };
            let pw = (tw + 44).max(240);
            fill_round_rect(fb, w, h, (w - pw) / 2, ty - 10, pw, 26 + 7 * scale as i32, 14, 0x101a26, 0.72 * a);
            draw_text(fb, w, h, tx, ty, &hud.toast, scale, 0xffd27a, a, true);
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

        // 暂停遮罩
        if hud.paused {
            fill_rect(fb, w, h, 0, 0, w, h, 0x0a1018, 0.62);
            let title = "PAUSED";
            let tw = text_width(title, 5) as i32;
            draw_text(fb, w, h, (w - tw) / 2, h / 2 - 64, title, 5, 0xffffff, 1.0, true);
            let l1 = "ESC RESUME     Q QUIT";
            let l1w = text_width(l1, 2) as i32;
            draw_text(fb, w, h, (w - l1w) / 2, h / 2 + 6, l1, 2, 0xffd27a, 0.98, false);
            let l2 = "W/S DRIVE  A/D TURN  Q/E TURRET  SPACE FIRE";
            let l2w = text_width(l2, 1) as i32;
            draw_text(fb, w, h, (w - l2w) / 2, h / 2 + 42, l2, 1, 0xffffff, 0.82, false);
            let l3 = "1 HE  2 AP  F MACHINE GUN  C CAMERA  M MAP  R TANK";
            let l3w = text_width(l3, 1) as i32;
            draw_text(fb, w, h, (w - l3w) / 2, h / 2 + 62, l3, 1, 0xffffff, 0.82, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(fb: &mut [u32], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, color: u32, alpha: f32) {
    if alpha <= 0.0 || rw <= 0 || rh <= 0 {
        return;
    }
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + rw).min(w);
    let y1 = (y + rh).min(h);
    for yy in y0..y1 {
        for xx in x0..x1 {
            blend_px(fb, w, h, xx, yy, color, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_progress_bar(
    fb: &mut [u32], w: i32, h: i32, x: i32, y: i32, bw: i32, bh: i32,
    frac: f32, color: u32, bg: u32, alpha: f32,
) {
    fill_rect(fb, w, h, x, y, bw, bh, bg, alpha);
    let fw = ((bw as f32) * frac.clamp(0.0, 1.0)).round() as i32;
    if fw > 0 {
        fill_rect(fb, w, h, x, y, fw, bh, color, alpha);
    }
}

fn draw_minimap(fb: &mut [u32], w: i32, h: i32, mm: &MinimapData, px: i32, py: i32, size: i32) {
    fill_round_rect(fb, w, h, px, py, size, size, 14, 0x101a26, 0.68);
    let inset = 10;
    let ms = size - inset * 2;
    let mx = px + inset;
    let my = py + inset;
    let rng = CAMPUS_HALF + 2.0;
    let sc = ms as f32 / (2.0 * rng);
    let map_x = |x: f32| mx + ((x + rng) * sc) as i32;
    let map_y = |z: f32| my + ((z + rng) * sc) as i32;
    // 底图（草地）
    fill_rect(fb, w, h, mx, my, ms, ms, 0x35503a, 0.92);
    // 道路轴线
    fill_rect(fb, w, h, map_x(-3.5), my, (7.0 * sc) as i32, ms, 0x6e6656, 0.85);
    fill_rect(fb, w, h, mx, map_y(2.5), ms, (5.0 * sc) as i32, 0x6e6656, 0.85);
    // 建筑（完好度决定颜色）
    for r in &mm.rects {
        let x0 = map_x(r.x0);
        let y0 = map_y(r.z0);
        let rw = ((r.x1 - r.x0) * sc).max(2.0) as i32;
        let rh = ((r.z1 - r.z0) * sc).max(2.0) as i32;
        let intact = r.intact.clamp(0.0, 1.0);
        let col = mix_color(0x4a3b36, 0xf0e2c4, intact);
        fill_rect(fb, w, h, x0, y0, rw, rh, col, 0.95);
    }
    // 存活道具（绿点）
    for &(x, z) in &mm.props {
        let c = 0x7ad06a;
        blend_px(fb, w, h, map_x(x), map_y(z), c, 0.95);
    }
    // 车辆（黄点=完好，红点=残骸）
    for &(x, z, alive) in &mm.vehicles {
        let c = if alive { 0xffd24a } else { 0x8a3a32 };
        let cx = map_x(x);
        let cy = map_y(z);
        fill_rect(fb, w, h, cx - 1, cy - 1, 3, 3, c, 0.95);
    }
    // 坦克箭头
    let tx = map_x(mm.tank_x) as f32;
    let ty = map_y(mm.tank_z) as f32;
    let (sh, ch) = mm.heading.sin_cos();
    let (fx, fz) = (sh, -ch);
    for s in 0..=8 {
        let f = s as f32 * 0.9;
        let cxp = (tx + fx * f) as i32;
        let cyp = (ty + fz * f) as i32;
        let wide = (4 - s / 2).max(1);
        fill_rect(fb, w, h, cxp - wide, cyp, wide * 2, 2, 0xff5a3c, 0.98);
    }
    // 炮管方向
    let ta = mm.heading + mm.turret;
    let (ts, tc) = ta.sin_cos();
    for s in 0..=10 {
        let f = s as f32 * 0.8;
        blend_px(fb, w, h, (tx + ts * f) as i32, (ty - tc * f) as i32, 0xffffff, 0.85);
    }
    draw_text(fb, w, h, px + 12, py + size - 16, "N", 1, 0x9fc6e8, 0.85, false);
    let s = "CAMPUS MAP";
    let sw = text_width(s, 1);
    draw_text(fb, w, h, px + size - 12 - sw, py + size - 16, s, 1, 0x9fc6e8, 0.75, false);
}

// ---------------- 校园地面颜色（解析覆盖率抗锯齿） ----------------
// 每个像素拿到世界坐标 (wx, wz) 和该行像素在地面上的世界尺寸 fp。
// 对边界/细线用 1 像素宽的线性斜坡计算覆盖率，再做颜色混合——等价于对程序化图案做精确面积采样，
// 不依赖超采样就能让跑道、白线、铺砖缝保持平滑。
#[inline]
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// 轴对齐矩形覆盖率：dx/dz 是到矩形边界的世界距离，除以像素尺寸 fp 得到像素距离。
#[inline]
fn rect_cov(wx: f32, wz: f32, cx: f32, cz: f32, hx: f32, hz: f32, inv_fp: f32) -> f32 {
    let dx = (wx - cx).abs() - hx;
    let dz = (wz - cz).abs() - hz;
    clamp01(0.5 - dx * inv_fp) * clamp01(0.5 - dz * inv_fp)
}

/// 田径场（红色跑道 + 绿茵球场 + 白线），返回 (颜色, 外边界覆盖率)。
#[inline]
fn track_albedo_aa(wx: f32, wz: f32, inv_fp: f32) -> (u32, f32) {
    let tx = (wx - TRACK_CX).abs() - TRACK_HALF_LEN;
    let dx = if tx > 0.0 { tx } else { 0.0 };
    let dz = wz - TRACK_CZ;
    let d = (dx * dx + dz * dz).sqrt();
    let outer_cov = clamp01(0.5 - (d - TRACK_OUTER) * inv_fp);
    if outer_cov <= 0.0 {
        return (0, 0.0);
    }
    // 球场 vs 跑道（内边界平滑过渡）
    let field_cov = clamp01(0.5 - (d - TRACK_INNER) * inv_fp);
    let mut col = if field_cov <= 0.0 {
        TRACK_COLOR
    } else if field_cov >= 1.0 {
        GRASS_FIELD
    } else {
        mix_color(TRACK_COLOR, GRASS_FIELD, field_cov)
    };

    // 跑道线：内圈、外圈、每 1.275m 一条分道线
    let inner_line = clamp01(0.5 + (0.0425 - (d - (TRACK_INNER + 0.0425)).abs()) * inv_fp);
    let outer_line = clamp01(0.5 + (0.0425 - (d - (TRACK_OUTER - 0.0425)).abs()) * inv_fp);
    let rel = d - TRACK_INNER;
    let lf = rel * (1.0 / 1.275);
    let lfrac = lf - lf.floor();
    let ldist = lfrac.min(1.0 - lfrac) * 1.275;
    let lane_line = clamp01(0.5 + (0.0375 - ldist) * inv_fp);
    let line_cov = inner_line.max(outer_line).max(lane_line);
    if line_cov >= 1.0 {
        col = LINE_COLOR;
    } else if line_cov > 0.0 {
        col = mix_color(col, LINE_COLOR, line_cov);
    }

    // 球场白线：中线 + 中圈
    if field_cov > 0.0 {
        let cx = wx - TRACK_CX;
        let c = (cx * cx + dz * dz).sqrt();
        let circle = clamp01(0.5 + (0.07 - (c - 2.2).abs()) * inv_fp);
        let bar_x = clamp01(0.5 - (cx.abs() - 0.07) * inv_fp);
        let bar_z = clamp01(0.5 - (dz.abs() - 3.2) * inv_fp);
        let f_line = circle.max(bar_x * bar_z) * field_cov;
        if f_line >= 1.0 {
            col = LINE_COLOR;
        } else if f_line > 0.0 {
            col = mix_color(col, LINE_COLOR, f_line);
        }
    }
    (col, outer_cov)
}

#[inline]
fn ground_albedo_aa(wx: f32, wz: f32, fp: f32, inv_fp: f32, decals: &[u8]) -> u32 {
    let mut col = GRASS_COLOR;

    // ---------- 田径场 ----------
    let pad = fp * 1.5;
    if wx > TRACK_CX - TRACK_HALF_LEN - TRACK_OUTER - pad
        && wx < TRACK_CX + TRACK_HALF_LEN + TRACK_OUTER + pad
        && wz > TRACK_CZ - TRACK_OUTER - pad
        && wz < TRACK_CZ + TRACK_OUTER + pad
    {
        let (tc, cov) = track_albedo_aa(wx, wz, inv_fp);
        if cov >= 1.0 {
            col = tc;
        } else if cov > 0.0 {
            col = mix_color(col, tc, cov);
        }
    }

    // ---------- 地面贴花：永久焦痕 / 履带印（世界空间纹理采样） ----------
    let dec_scale = DECAL_N as f32 / (2.0 * DECAL_HALF);
    let dpx = ((wx + DECAL_HALF) * dec_scale) as i32;
    let dpz = ((wz + DECAL_HALF) * dec_scale) as i32;
    let mut dec_tread = false;
    let mut dec_scorch = 0.0f32;
    if dpx >= 0 && dpz >= 0 && dpx < DECAL_N as i32 && dpz < DECAL_N as i32 {
        let d = decals[dpz as usize * DECAL_N + dpx as usize];
        if d >= 128 {
            dec_tread = true;
        } else if d > 0 {
            dec_scorch = d as f32 / 127.0;
        }
    }
    if dec_tread {
        col = mix_color(col, 0x6e5a44, 0.42);
    }

    // ---------- 篮球场（蓝绿场地 + 白线） ----------
    let in_court = wx > -24.0 - fp && wx < -12.0 + fp && wz > 24.0 - fp && wz < 34.0 + fp;
    if in_court {
        let cc_cov = rect_cov(wx, wz, -18.0, 29.0, 5.2, 3.6, inv_fp);
        if cc_cov > 0.0 {
            let mut ccol = 0x4a8f7a;
            let lx = (wx + 18.0).abs();
            let lz = (wz - 29.0).abs();
            let boundary = rect_cov(wx, wz, -18.0, 29.0, 5.0, 3.4, inv_fp) - rect_cov(wx, wz, -18.0, 29.0, 4.88, 3.28, inv_fp);
            let center = clamp01(0.5 + (0.06 - lx) * inv_fp) * clamp01(0.5 - (lz - 3.3) * inv_fp);
            let ring_d = ((lx * lx + lz * lz).sqrt() - 1.5).abs();
            let ring = clamp01(0.5 + (0.06 - ring_d) * inv_fp);
            let line = boundary.clamp(0.0, 1.0).max(center).max(ring);
            if line > 0.0 {
                ccol = mix_color(ccol, LINE_COLOR, line);
            }
            col = mix_color(col, ccol, cc_cov);
        }
    }

    // ---------- 停车场（沥青 + 车位线） ----------
    let in_park = wx > 22.0 - fp && wx < 50.0 + fp && wz > 50.5 - fp && wz < 63.5 + fp;
    if in_park {
        let pc_cov = rect_cov(wx, wz, 36.0, 57.0, 13.5, 6.0, inv_fp);
        if pc_cov > 0.0 {
            let mut pcol = 0x54585e;
            let gx = (wx - 22.0) * (1.0 / 3.0);
            let fx = gx - gx.floor();
            let dx = (fx - 0.5).abs() * 3.0;
            let stall = clamp01(0.5 + (0.055 - dx) * inv_fp) * rect_cov(wx, wz, 36.0, 57.0, 13.2, 5.4, inv_fp);
            if stall > 0.0 {
                pcol = mix_color(pcol, LINE_COLOR, stall * 0.9);
            }
            col = mix_color(col, pcol, pc_cov);
        }
    }

    // ---------- 校园铺装路面 / 广场（覆盖率 + 1.6m 铺砖缝） ----------
    let in_plaza =
        wx > -18.0 - fp && wx < 18.0 + fp && wz > -18.0 - fp && wz < -6.0 + fp;
    let in_main =
        wx > -3.5 - fp && wx < 3.5 + fp && wz > -18.0 - fp && wz < CAMPUS_HALF - 1.0 + fp;
    let in_cross = wz > 2.5 - fp && wz < 7.5 + fp && wx > -CAMPUS_HALF + 2.0 - fp && wx < CAMPUS_HALF - 2.0 + fp;
    let in_north = wz > -33.5 - fp && wz < -30.5 + fp && wx > -54.0 - fp && wx < 54.0 + fp;
    let in_west = wx > -22.0 - fp && wx < -19.0 + fp && wz > -30.5 - fp && wz < 42.0 + fp;
    let in_east = wx > 17.0 - fp && wx < 20.0 + fp && wz > -30.5 - fp && wz < 42.0 + fp;
    if in_plaza || in_main || in_cross || in_north || in_west || in_east {
        let cp = if in_plaza { rect_cov(wx, wz, 0.0, -12.0, 18.0, 6.0, inv_fp) } else { 0.0 };
        let cm = if in_main { rect_cov(wx, wz, 0.0, 25.5, 3.5, 43.5, inv_fp) } else { 0.0 };
        let cc = if in_cross { rect_cov(wx, wz, 0.0, 5.0, 66.0, 2.5, inv_fp) } else { 0.0 };
        let cn = if in_north { rect_cov(wx, wz, 0.0, -32.0, 52.0, 1.5, inv_fp) } else { 0.0 };
        let cw = if in_west { rect_cov(wx, wz, -20.5, 5.75, 1.5, 36.25, inv_fp) } else { 0.0 };
        let ce = if in_east { rect_cov(wx, wz, 18.5, 5.75, 1.5, 36.25, inv_fp) } else { 0.0 };
        let p = 1.0 - (1.0 - cp) * (1.0 - cm) * (1.0 - cc) * (1.0 - cn) * (1.0 - cw) * (1.0 - ce);
        if p > 0.0 {
            // 铺砖缝：每 1.6m 一条，半宽 0.056m
            let gx = wx * 0.625;
            let fx = gx - gx.floor();
            let dx = fx.min(1.0 - fx) * 1.6;
            let gz = wz * 0.625;
            let fz = gz - gz.floor();
            let dz = fz.min(1.0 - fz) * 1.6;
            let sx = clamp01(0.5 + (0.056 - dx) * inv_fp);
            let sz = clamp01(0.5 + (0.056 - dz) * inv_fp);
            let seam = 1.0 - (1.0 - sx) * (1.0 - sz);
            let pc = if seam <= 0.0 {
                PATH_COLOR
            } else if seam >= 1.0 {
                PATH_LINE
            } else {
                mix_color(PATH_COLOR, PATH_LINE, seam)
            };
            col = if p >= 1.0 { pc } else { mix_color(col, pc, p) };
        }
    }
    if dec_scorch > 0.0 {
        col = mix_color(col, 0x1d1712, dec_scorch * 0.72);
    }
    col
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
    let dw0dx = (v1.y - v2.y) * inv_area;
    let dw0dy = (v2.x - v1.x) * inv_area;
    let dw1dx = (v2.y - v0.y) * inv_area;
    let dw1dy = (v0.x - v2.x) * inv_area;
    let dw2dx = (v0.y - v1.y) * inv_area;
    let dw2dy = (v1.x - v0.x) * inv_area;
    let (iz0, iz1, iz2) = (v0.inv_z, v1.inv_z, v2.inv_z);
    let (f0, f1, f2) = (v0.fog, v1.fog, v2.fog);
    let has_fog = f0 > 0.001 || f1 > 0.001 || f2 > 0.001;
    // 深度与雾沿着扫描线是线性的：每像素只需一次加法
    let diz_dx = dw0dx * iz0 + dw1dx * iz1 + dw2dx * iz2;
    let dfog_dx = dw0dx * f0 + dw1dx * f1 + dw2dx * f2;

    let start_x = min_x as f32 + 0.5;
    let start_y = min_y as f32 + 0.5;
    let mut w0_row = edge(v1.x, v1.y, v2.x, v2.y, start_x, start_y) * inv_area;
    let mut w1_row = edge(v2.x, v2.y, v0.x, v0.y, start_x, start_y) * inv_area;
    let mut w2_row = edge(v0.x, v0.y, v1.x, v1.y, start_x, start_y) * inv_area;
    let min_xf = min_x as f32;

    for y in min_y..=max_y {
        // 行内扫描线：三个重心权重都 >= 0 的像素下标区间 [xs, xe]
        let mut lo = min_xf;
        let mut hi = max_x as f32;
        let mut empty = false;
        for (wr, d) in [(w0_row, dw0dx), (w1_row, dw1dx), (w2_row, dw2dx)] {
            if d > 1e-12 {
                let xb = min_xf - wr / d;
                if xb > lo {
                    lo = xb;
                }
            } else if d < -1e-12 {
                let xb = min_xf - wr / d;
                if xb < hi {
                    hi = xb;
                }
            } else if wr < 0.0 {
                empty = true;
            }
        }
        if !empty && lo <= hi {
            let xs = (lo.ceil() as i32).max(min_x);
            let xe = (hi.floor() as i32).min(max_x);
            if xs <= xe {
                let dxs = xs as f32 - min_xf;
                let mut inv_z = w0_row * iz0 + w1_row * iz1 + w2_row * iz2 + diz_dx * dxs;
                let mut fog = w0_row * f0 + w1_row * f1 + w2_row * f2 + dfog_dx * dxs;
                let row = y as usize * w;
                if !has_fog {
                    for x in xs..=xe {
                        let idx = row + x as usize;
                        if inv_z > depth[idx] {
                            depth[idx] = inv_z;
                            fb[idx] = color;
                        }
                        inv_z += diz_dx;
                    }
                } else {
                    for x in xs..=xe {
                        let idx = row + x as usize;
                        if inv_z > depth[idx] {
                            depth[idx] = inv_z;
                            fb[idx] = if fog <= 0.001 {
                                color
                            } else if fog >= 0.999 {
                                FOG_COLOR
                            } else {
                                mix_color(color, FOG_COLOR, fog)
                            };
                        }
                        inv_z += diz_dx;
                        fog += dfog_dx;
                    }
                }
            }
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
        let mut r = Renderer::with_ss(width, height, 2, &mut w);
        let cam = Camera::look_at(
            Vec3::new(0.0, 4.9, 13.8),
            Vec3::new(0.0, 1.6, -2.0),
            60.0,
            width as f32 / height as f32,
        );
        let hud = HudState::default();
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
    fn avg4_averages_four_pixels() {
        assert_eq!(avg4(0xFFFFFF, 0xFFFFFF, 0xFFFFFF, 0xFFFFFF), 0xFCFCFC);
        assert_eq!(avg4(0xFFFFFF, 0x000000, 0x000000, 0x000000), 0x3F3F3F);
        assert_eq!(avg4(0xFF0000, 0x0000FF, 0x000000, 0x000000), 0x3F003F);
    }

    #[test]
    fn ground_aa_blends_boundaries() {
        // 主路边界 x = 3.5：像素中心正好落在边界上，覆盖率应为 50%
        let none = vec![0u8; DECAL_N * DECAL_N];
        let mid = ground_albedo_aa(3.5, 20.0, 0.1, 10.0, &none);
        assert_ne!(mid, PATH_COLOR);
        assert_ne!(mid, GRASS_COLOR);
        assert_eq!(ground_albedo_aa(5.0, 20.0, 0.1, 10.0, &none), GRASS_COLOR);
        assert_eq!(ground_albedo_aa(2.0, 20.0, 0.1, 10.0, &none), PATH_COLOR);
        // 田径场：内场/跑道边界处同样应有混合色
        let edge = ground_albedo_aa(
            crate::scene::TRACK_CX + crate::scene::TRACK_HALF_LEN + crate::scene::TRACK_INNER,
            crate::scene::TRACK_CZ,
            0.1,
            10.0,
            &none,
        );
        assert_ne!(edge, GRASS_FIELD);
        assert_ne!(edge, TRACK_COLOR);
    }

    #[test]
    fn dynamic_buffers_do_not_grow_unbounded() {
        let mut w = World::new(DEFAULT_SEED);
        let (width, height) = (192usize, 128usize);
        let mut r = Renderer::with_ss(width, height, 2, &mut w);
        let cam = Camera::look_at(
            Vec3::new(2.1, 4.4, 13.4),
            Vec3::new(0.5, 1.65, 0.8),
            60.0,
            width as f32 / height as f32,
        );
        let hud = HudState::default();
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
