//! bike_town —— 小孩骑自行车逛小镇：游戏核心逻辑（no_std, wasm32-unknown-unknown）
//!
//! 职责：
//!   1. 程序化生成小镇布局（房子/树/路灯），通过导出内存给 JS 读取建场景
//!   2. 自行车运动学物理（加速/刹车/转向/倾斜/倒车）
//!   3. 碰撞检测与响应（房屋 AABB、树/灯圆柱、世界边界）
//!   4. 道路判定（路面速度快、草地慢且颠簸）
//!
//! 不依赖 std / wasm-bindgen / libm，产物 < 20 KB。
//! 状态通过 `state_ptr()` 暴露为 11 个 f32，JS 直接用 Float32Array 视图零拷贝读取。

#![no_std]
#![no_main]

use core::panic::PanicInfo;

#[panic_handler]
fn ph(_i: &PanicInfo) -> ! {
    loop {}
}

// ---------- 常量 ----------
const PI: f32 = 3.14159265;
const PITCH: f32 = 36.0; // 街区间距（道路中心线间隔）
const ROAD: f32 = 8.0; // 道路宽
const HALF: f32 = 90.0; // 世界半宽（最外侧道路中心线）
const GRID: i32 = 5; // 街区行列数
const MAX_ITEMS: usize = 700;
const STRIDE: usize = 8; // 每条布局记录 8 个 f32

// ---------- 状态 ----------
#[repr(C)]
pub struct State {
    x: f32,
    z: f32,
    heading: f32, // 朝向（0 = 朝 -Z）
    speed: f32,   // m/s（负 = 倒车）
    lean: f32,    // 车身侧倾（弧度）
    pedal: f32,   // 踏板相位（rad）
    wheel: f32,   // 车轮累计转角（rad）
    bump: f32,    // 碰撞/颠簸强度 0..1（用于镜头震动）
    on_road: f32, // 1 = 路面, 0 = 草地
    collisions: f32,
    odo: f32, // 里程 m
}

static mut STATE: State = State {
    x: 0.0,
    z: 0.0,
    heading: 0.0,
    speed: 0.0,
    lean: 0.0,
    pedal: 0.0,
    wheel: 0.0,
    bump: 0.0,
    on_road: 1.0,
    collisions: 0.0,
    odo: 0.0,
};

// 布局记录：[type, x, z, rot, w, d, h, extra]
//  type 1 = 房子(墙色=extra)  2 = 树(冠半径=w, 高=h, 变体=extra)
//  3 = 路灯(高=h)            4 = 灌木
static mut LAYOUT: [f32; MAX_ITEMS * STRIDE] = [0.0; MAX_ITEMS * STRIDE];
static mut LAYOUT_LEN: i32 = 0;
static mut RNG: u32 = 1;

// ---------- 小工具 ----------
fn rnd() -> u32 {
    unsafe {
        RNG ^= RNG << 13;
        RNG ^= RNG >> 17;
        RNG ^= RNG << 5;
        RNG
    }
}
fn rf(max: f32) -> f32 {
    ((rnd() & 0xFFFF) as f32 / 65535.0) * max
}
fn ri(max: u32) -> u32 {
    rnd() % max
}

/// no_std 下没有 f32::floor（本游戏数值范围小，trunc 足够）
fn ffloor(x: f32) -> f32 {
    let t = x as i32 as f32;
    if x < t { t - 1.0 } else { t }
}

/// no_std 下没有 f32::sqrt，用位技巧取初值 + 3 次 Newton 迭代
fn fsqrt(v: f32) -> f32 {
    if v <= 1e-9 {
        return 0.0;
    }
    let mut g = f32::from_bits((v.to_bits() + 0x3f80_0000) / 2);
    g = (g + v / g) * 0.5;
    g = (g + v / g) * 0.5;
    (g + v / g) * 0.5
}

/// 快速 sin（-pi..pi 上 7 阶多项式，误差 ~1e-5，游戏足够）
fn fsin(a: f32) -> f32 {
    let mut x = a - 2.0 * PI * ffloor(a / (2.0 * PI) + 0.5);
    let x2 = x * x;
    x -= x * x2 * (1.0 / 6.0) - x * x2 * x2 * (1.0 / 120.0) + x * x2 * x2 * x2 * (1.0 / 5040.0);
    x
}
fn fcos(a: f32) -> f32 {
    fsin(a + PI / 2.0)
}

fn push(t: f32, x: f32, z: f32, rot: f32, w: f32, d: f32, h: f32, extra: f32) {
    unsafe {
        let i = LAYOUT_LEN as usize;
        if i >= MAX_ITEMS {
            return;
        }
        let b = i * STRIDE;
        LAYOUT[b] = t;
        LAYOUT[b + 1] = x;
        LAYOUT[b + 2] = z;
        LAYOUT[b + 3] = rot;
        LAYOUT[b + 4] = w;
        LAYOUT[b + 5] = d;
        LAYOUT[b + 6] = h;
        LAYOUT[b + 7] = extra;
        LAYOUT_LEN += 1;
    }
}

fn near_house(x: f32, z: f32, margin: f32) -> bool {
    unsafe {
        let n = LAYOUT_LEN;
        let mut i = 0;
        while i < n {
            let b = i as usize * STRIDE;
            if LAYOUT[b] == 1.0 {
                let dx = x - LAYOUT[b + 1];
                let dz = z - LAYOUT[b + 2];
                let ex = LAYOUT[b + 4] * 0.5 + margin;
                let ez = LAYOUT[b + 5] * 0.5 + margin;
                if dx.abs() < ex && dz.abs() < ez {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}

fn on_road(x: f32, z: f32) -> bool {
    // 道路中心线在 -HALF + PITCH*k（k=0..GRID），街区中心在 36k-72
    let lx = ffloor((x + HALF) / PITCH + 0.5) * PITCH - HALF;
    let lz = ffloor((z + HALF) / PITCH + 0.5) * PITCH - HALF;
    (x - lx).abs() < ROAD * 0.5 + 0.4 || (z - lz).abs() < ROAD * 0.5 + 0.4
}

// ---------- 导出接口 ----------
#[no_mangle]
pub extern "C" fn init(seed: u32) {
    unsafe {
        RNG = if seed == 0 { 0xACE1_2345 } else { seed };
        LAYOUT_LEN = 0;
        STATE.x = 18.0; // 出生在路口（x=18 竖路 ∩ z=18 横路），朝 -Z 直行
        STATE.z = 18.0;
        STATE.heading = 0.0;
        STATE.speed = 0.0;
        STATE.lean = 0.0;
        STATE.pedal = 0.0;
        STATE.wheel = 0.0;
        STATE.bump = 0.0;
        STATE.collisions = 0.0;
        STATE.odo = 0.0;

        // 街区（中心 = -72 + 36k，k=0..4）
        let mut bx = 0;
        while bx < GRID {
            let mut bz = 0;
            while bz < GRID {
                let cx = -72.0 + 36.0 * bx as f32;
                let cz = -72.0 + 36.0 * bz as f32;

                // 每街区 2x2 槽位放房子
                let mut sx = 0;
                while sx < 2 {
                    let mut sz = 0;
                    while sz < 2 {
                        if rf(1.0) < 0.78 {
                            let px = cx + if sx == 0 { -6.6 } else { 6.6 } + rf(2.2) - 1.1;
                            let pz = cz + if sz == 0 { -6.6 } else { 6.6 } + rf(2.2) - 1.1;
                            let w = 5.0 + rf(3.0);
                            let d = 5.0 + rf(3.0);
                            let h = 3.2 + rf(3.2);
                            let rot = (ri(4) as f32) * PI / 2.0;
                            let col = ri(6) as f32;
                            push(1.0, px, pz, rot, w, d, h, col);
                        }
                        sz += 1;
                    }
                    sx += 1;
                }

                // 树 3~6 棵
                let n = 3 + ri(4);
                let mut i = 0;
                while i < n {
                    let tx = cx + rf(23.0) - 11.5;
                    let tz = cz + rf(23.0) - 11.5;
                    if !near_house(tx, tz, 1.5) {
                        push(
                            2.0,
                            tx,
                            tz,
                            rf(PI),
                            0.9 + rf(0.9),
                            0.0,
                            2.4 + rf(2.2),
                            ri(3) as f32,
                        );
                    }
                    i += 1;
                }

                // 灌木 2~4
                let m = 2 + ri(3);
                let mut j = 0;
                while j < m {
                    let sx2 = cx + rf(26.0) - 13.0;
                    let sz2 = cz + rf(26.0) - 13.0;
                    if !near_house(sx2, sz2, 1.0) {
                        push(4.0, sx2, sz2, rf(PI), 0.0, 0.0, 0.0, 0.0);
                    }
                    j += 1;
                }
                bz += 1;
            }
            bx += 1;
        }

        // 路灯：沿每条道路两侧，每 18 m 一盏；交叉口处不放灯
        let mut line = 0;
        while line <= GRID {
            let l = -HALF + PITCH * line as f32;
            let mut t = 0;
            while t < 11 {
                let p = -HALF + 18.0 * t as f32;
                // (p+HALF) 是 PITCH 的倍数 => 该点落在交叉口上，跳过
                if ((p + HALF) % PITCH).abs() > 0.5 {
                    push(3.0, l + 5.3, p, 0.0, 0.0, 0.0, 5.6, 0.0); // 竖路 x=l 两侧
                    push(3.0, l - 5.3, p, 0.0, 0.0, 0.0, 5.6, 0.0);
                    push(3.0, p, l + 5.3, PI / 2.0, 0.0, 0.0, 5.6, 0.0); // 横路 z=l 两侧
                    push(3.0, p, l - 5.3, PI / 2.0, 0.0, 0.0, 5.6, 0.0);
                }
                t += 1;
            }
            line += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn state_ptr() -> *const f32 {
    core::ptr::addr_of!(STATE) as *const f32
}

#[no_mangle]
pub extern "C" fn layout_ptr() -> *const f32 {
    core::ptr::addr_of!(LAYOUT) as *const f32
}

#[no_mangle]
pub extern "C" fn layout_len() -> i32 {
    unsafe { LAYOUT_LEN }
}

// ---------- 物理更新 ----------
#[no_mangle]
pub extern "C" fn update(dt: f32, throttle: f32, brake: f32, steer: f32) {
    let dt = if dt > 0.05 { 0.05 } else { dt };
    unsafe {
        let road = on_road(STATE.x, STATE.z);
        STATE.on_road = if road { 1.0 } else { 0.0 };
        let maxs = if road { 13.0 } else { 5.5 };

        // 加速 / 阻力 / 刹车（含倒车）
        if throttle > 0.0 && STATE.speed < maxs {
            STATE.speed += (if road { 7.5 } else { 3.5 }) * throttle * dt;
        }
        STATE.speed -= STATE.speed * 0.22 * dt;
        if brake > 0.0 {
            if STATE.speed > 0.15 {
                STATE.speed -= 14.0 * brake * dt;
            } else {
                STATE.speed -= 3.2 * brake * dt;
                if STATE.speed < -3.0 {
                    STATE.speed = -3.0;
                }
            }
        }
        if STATE.speed > maxs {
            STATE.speed -= 9.0 * dt;
        }

        // 转向：低速钝、高速略收窄；倒车时方向相反
        let sp = STATE.speed;
        let dir = if sp >= 0.0 { 1.0 } else { -1.0 };
        let sgn = if steer >= 0.0 { 1.0 } else { -1.0 };
        let eff = steer.abs().min(1.0) * sgn * dir;
        let rate = eff * 1.8 * (sp.abs() / 4.0).min(1.0) / (1.0 + sp.abs() * 0.05);
        STATE.heading += rate * dt;

        // 侧倾 = 弯道离心感
        let target = (rate * sp * 0.15).max(-0.7).min(0.7);
        STATE.lean += (target - STATE.lean) * dt.min(1.0) * 6.0;

        // 位置积分（heading=0 朝 -Z）
        STATE.x += fsin(STATE.heading) * sp * dt;
        STATE.z -= fcos(STATE.heading) * sp * dt;
        STATE.wheel += sp * dt / 0.34;
        STATE.pedal += sp.abs() * dt * 1.6;
        STATE.odo += sp.abs() * dt;

        // 世界边界
        let b = HALF + 3.0;
        if STATE.x > b {
            STATE.x = b;
            STATE.speed = 0.0;
            STATE.bump = 1.0;
        }
        if STATE.x < -b {
            STATE.x = -b;
            STATE.speed = 0.0;
            STATE.bump = 1.0;
        }
        if STATE.z > b {
            STATE.z = b;
            STATE.speed = 0.0;
            STATE.bump = 1.0;
        }
        if STATE.z < -b {
            STATE.z = -b;
            STATE.speed = 0.0;
            STATE.bump = 1.0;
        }

        // 碰撞：房子 AABB / 树·灯·灌木圆柱
        let n = LAYOUT_LEN;
        let mut i = 0;
        while i < n {
            let base = i as usize * STRIDE;
            let t = LAYOUT[base];
            let dx = STATE.x - LAYOUT[base + 1];
            let dz = STATE.z - LAYOUT[base + 2];
            if t == 1.0 {
                let rot = LAYOUT[base + 3];
                let (mut w, mut d) = (LAYOUT[base + 4], LAYOUT[base + 5]);
                // rot 是 90° 的倍数：非 0/180 时交换宽深
                if ((rot / (PI / 2.0)) as i32).rem_euclid(2) == 1 {
                    core::mem::swap(&mut w, &mut d);
                }
                let ex = w * 0.5 + 0.55;
                let ez = d * 0.5 + 0.55;
                if dx.abs() < ex && dz.abs() < ez {
                    let px = ex - dx.abs();
                    let pz = ez - dz.abs();
                    if px < pz {
                        STATE.x += if dx > 0.0 { px } else { -px };
                    } else {
                        STATE.z += if dz > 0.0 { pz } else { -pz };
                    }
                    if STATE.speed.abs() > 2.0 {
                        STATE.bump = 1.0;
                        STATE.collisions += 1.0;
                    }
                    STATE.speed *= -0.2;
                }
            } else if t == 2.0 || t == 3.0 {
                let r = if t == 2.0 { 0.75 } else { 0.4 } + 0.5;
                let d2 = dx * dx + dz * dz;
                if d2 < r * r {
                    let dist = fsqrt(d2).max(0.001);
                    let pushout = r - dist;
                    STATE.x += dx / dist * pushout;
                    STATE.z += dz / dist * pushout;
                    if STATE.speed.abs() > 2.5 {
                        STATE.bump = 1.0;
                        STATE.collisions += 1.0;
                    }
                    STATE.speed *= 0.35;
                }
            }
            i += 1;
        }

        STATE.bump = (STATE.bump - dt * 2.5).max(0.0);
    }
}
