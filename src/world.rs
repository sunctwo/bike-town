//! 小镇程序化生成 + 自行车物理 + 碰撞。逻辑从 v0.1.0 的 Rust/WASM 核心完整移植到原生 Rust。

pub const HALF: f32 = 90.0; // 世界半宽（最外侧道路中心线）
pub const PITCH: f32 = 36.0; // 街区间距（道路中心线间隔）
pub const ROAD: f32 = 8.0; // 道路宽
pub const GRID: i32 = 5; // 街区行列数
pub const WALL: f32 = HALF + 3.0; // 物理边界
pub const DEFAULT_SEED: u32 = 7;
pub const MAX_ITEMS: usize = 700;

const PI: f32 = std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    House,
    Tree,
    Lamp,
    Bush,
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub kind: Kind,
    pub x: f32,
    pub z: f32,
    pub rot: f32,
    pub w: f32,
    pub d: f32,
    pub h: f32,
    /// 房子 = 配色索引；树 = 树冠变体（0/1 球形，2 锥形）
    pub extra: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub x: f32,
    pub z: f32,
    pub heading: f32, // 0 = 朝 -Z
    pub speed: f32,   // m/s（负 = 倒车）
    pub lean: f32,    // 车身侧倾（弧度）
    pub pedal: f32,   // 踏板相位（rad）
    pub wheel: f32,   // 车轮累计转角（rad）
    pub bump: f32,    // 碰撞/颠簸强度 0..1
    pub on_road: bool,
    pub collisions: u32,
    pub odo: f32, // 里程 m
    /// 最近一次转向输入（-1..1），仅用于前轮视觉转向
    pub steer_vis: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            x: 18.0,
            z: 18.0,
            heading: 0.0,
            speed: 0.0,
            lean: 0.0,
            pedal: 0.0,
            wheel: 0.0,
            bump: 0.0,
            on_road: true,
            collisions: 0,
            odo: 0.0,
            steer_vis: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Controls {
    pub throttle: f32,
    pub brake: f32,
    pub steer: f32,
}

#[derive(Clone, Debug)]
pub struct World {
    pub items: Vec<Item>,
    pub player: Player,
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn rf(&mut self, max: f32) -> f32 {
        ((self.next() & 0xFFFF) as f32 / 65535.0) * max
    }
    fn ri(&mut self, max: u32) -> u32 {
        self.next() % max
    }
}

impl World {
    pub fn new(seed: u32) -> Self {
        let seed = if seed == 0 { 0xACE1_2345 } else { seed };
        let mut rng = Rng(seed);
        let mut items: Vec<Item> = Vec::with_capacity(320);
        fn push_item(items: &mut Vec<Item>, it: Item) {
            if items.len() < MAX_ITEMS {
                items.push(it);
            }
        }

        let near_house = |items: &[Item], x: f32, z: f32, margin: f32| -> bool {
            items.iter().any(|it| {
                it.kind == Kind::House
                    && (x - it.x).abs() < it.w * 0.5 + margin
                    && (z - it.z).abs() < it.d * 0.5 + margin
            })
        };

        // 街区（中心 = -72 + 36k，k=0..4）
        for bx in 0..GRID {
            for bz in 0..GRID {
                let cx = -72.0 + 36.0 * bx as f32;
                let cz = -72.0 + 36.0 * bz as f32;

                // 每街区 2x2 槽位放房子
                for sx in 0..2 {
                    for sz in 0..2 {
                        if rng.rf(1.0) < 0.78 {
                            let px = cx + if sx == 0 { -6.6 } else { 6.6 } + rng.rf(2.2) - 1.1;
                            let pz = cz + if sz == 0 { -6.6 } else { 6.6 } + rng.rf(2.2) - 1.1;
                            let w = 5.0 + rng.rf(3.0);
                            let d = 5.0 + rng.rf(3.0);
                            let h = 3.2 + rng.rf(3.2);
                            let rot = rng.ri(4) as f32 * PI / 2.0;
                            let col = rng.ri(6) as f32;
                            push_item(
                                &mut items,
                                Item {
                                    kind: Kind::House,
                                    x: px,
                                    z: pz,
                                    rot,
                                    w,
                                    d,
                                    h,
                                    extra: col,
                                },
                            );
                        }
                    }
                }

                // 树 3~6 棵
                let n = 3 + rng.ri(4);
                for _ in 0..n {
                    let tx = cx + rng.rf(23.0) - 11.5;
                    let tz = cz + rng.rf(23.0) - 11.5;
                    if !near_house(&items, tx, tz, 1.5) {
                        push_item(
                            &mut items,
                            Item {
                                kind: Kind::Tree,
                                x: tx,
                                z: tz,
                                rot: rng.rf(PI),
                                w: 0.9 + rng.rf(0.9),
                                d: 0.0,
                                h: 2.4 + rng.rf(2.2),
                                extra: rng.ri(3) as f32,
                            },
                        );
                    }
                }

                // 灌木 2~4
                let m = 2 + rng.ri(3);
                for _ in 0..m {
                    let sx2 = cx + rng.rf(26.0) - 13.0;
                    let sz2 = cz + rng.rf(26.0) - 13.0;
                    if !near_house(&items, sx2, sz2, 1.0) {
                        push_item(
                            &mut items,
                            Item {
                                kind: Kind::Bush,
                                x: sx2,
                                z: sz2,
                                rot: rng.rf(PI),
                                w: 0.0,
                                d: 0.0,
                                h: 0.0,
                                extra: 0.0,
                            },
                        );
                    }
                }
            }
        }

        // 路灯：沿每条道路两侧，每 18 m 一盏；交叉口处不放灯
        for line in 0..=GRID {
            let l = -HALF + PITCH * line as f32;
            for t in 0..11 {
                let p = -HALF + 18.0 * t as f32;
                if ((p + HALF) % PITCH).abs() > 0.5 {
                    push_item(&mut items, Item { kind: Kind::Lamp, x: l + 5.3, z: p, rot: 0.0, w: 0.0, d: 0.0, h: 5.6, extra: 0.0 });
                    push_item(&mut items, Item { kind: Kind::Lamp, x: l - 5.3, z: p, rot: 0.0, w: 0.0, d: 0.0, h: 5.6, extra: 0.0 });
                    push_item(&mut items, Item { kind: Kind::Lamp, x: p, z: l + 5.3, rot: PI / 2.0, w: 0.0, d: 0.0, h: 5.6, extra: 0.0 });
                    push_item(&mut items, Item { kind: Kind::Lamp, x: p, z: l - 5.3, rot: PI / 2.0, w: 0.0, d: 0.0, h: 5.6, extra: 0.0 });
                }
            }
        }

        Self {
            items,
            player: Player::default(),
        }
    }

    pub fn reset_player(&mut self) {
        let steer_vis = 0.0;
        self.player = Player {
            steer_vis,
            ..Player::default()
        };
    }

    pub fn road_at(x: f32, z: f32) -> bool {
        let lx = ((x + HALF) / PITCH + 0.5).floor() * PITCH - HALF;
        let lz = ((z + HALF) / PITCH + 0.5).floor() * PITCH - HALF;
        (x - lx).abs() < ROAD * 0.5 + 0.4 || (z - lz).abs() < ROAD * 0.5 + 0.4
    }

    pub fn update(&mut self, dt: f32, c: Controls) {
        let dt = dt.clamp(0.0, 0.05);
        let p = &mut self.player;
        let road = Self::road_at(p.x, p.z);
        p.on_road = road;
        let maxs = if road { 13.0 } else { 5.5 };

        // 加速 / 阻力 / 刹车（含倒车）
        if c.throttle > 0.0 && p.speed < maxs {
            p.speed += (if road { 7.5 } else { 3.5 }) * c.throttle * dt;
        }
        p.speed -= p.speed * 0.22 * dt;
        if c.brake > 0.0 {
            if p.speed > 0.15 {
                p.speed -= 14.0 * c.brake * dt;
            } else {
                p.speed -= 3.2 * c.brake * dt;
                if p.speed < -3.0 {
                    p.speed = -3.0;
                }
            }
        }
        if p.speed > maxs {
            p.speed -= 9.0 * dt;
        }

        // 转向：低速钝、高速略收窄；倒车时方向相反
        let sp = p.speed;
        let dir = if sp >= 0.0 { 1.0 } else { -1.0 };
        let sgn = if c.steer >= 0.0 { 1.0 } else { -1.0 };
        let eff = c.steer.abs().min(1.0) * sgn * dir;
        let rate = eff * 1.8 * (sp.abs() / 4.0).min(1.0) / (1.0 + sp.abs() * 0.05);
        p.heading += rate * dt;
        p.steer_vis = c.steer.clamp(-1.0, 1.0);

        // 侧倾 = 弯道离心感
        let target = (rate * sp * 0.15).clamp(-0.7, 0.7);
        p.lean += (target - p.lean) * dt.min(1.0) * 6.0;

        // 位置积分（heading=0 朝 -Z）
        p.x += p.heading.sin() * sp * dt;
        p.z -= p.heading.cos() * sp * dt;
        p.wheel += sp * dt / 0.34;
        p.pedal += sp.abs() * dt * 1.6;
        p.odo += sp.abs() * dt;

        // 世界边界
        let b = WALL;
        if p.x > b {
            p.x = b;
            p.speed = 0.0;
            p.bump = 1.0;
        }
        if p.x < -b {
            p.x = -b;
            p.speed = 0.0;
            p.bump = 1.0;
        }
        if p.z > b {
            p.z = b;
            p.speed = 0.0;
            p.bump = 1.0;
        }
        if p.z < -b {
            p.z = -b;
            p.speed = 0.0;
            p.bump = 1.0;
        }

        // 碰撞：房子 AABB / 树·灯圆柱
        for it in &self.items {
            let dx = p.x - it.x;
            let dz = p.z - it.z;
            match it.kind {
                Kind::House => {
                    let mut w = it.w;
                    let mut d = it.d;
                    // rot 是 90° 的倍数：非 0/180 时交换宽深
                    if ((it.rot / (PI / 2.0)) as i32).rem_euclid(2) == 1 {
                        std::mem::swap(&mut w, &mut d);
                    }
                    let ex = w * 0.5 + 0.55;
                    let ez = d * 0.5 + 0.55;
                    if dx.abs() < ex && dz.abs() < ez {
                        let px = ex - dx.abs();
                        let pz = ez - dz.abs();
                        if px < pz {
                            p.x += if dx > 0.0 { px } else { -px };
                        } else {
                            p.z += if dz > 0.0 { pz } else { -pz };
                        }
                        if p.speed.abs() > 2.0 {
                            p.bump = 1.0;
                            p.collisions += 1;
                        }
                        p.speed *= -0.2;
                    }
                }
                Kind::Tree | Kind::Lamp => {
                    let r = if it.kind == Kind::Tree { 0.75 } else { 0.4 } + 0.5;
                    let d2 = dx * dx + dz * dz;
                    if d2 < r * r {
                        let dist = d2.sqrt().max(0.001);
                        let pushout = r - dist;
                        p.x += dx / dist * pushout;
                        p.z += dz / dist * pushout;
                        if p.speed.abs() > 2.5 {
                            p.bump = 1.0;
                            p.collisions += 1;
                        }
                        p.speed *= 0.35;
                    }
                }
                Kind::Bush => {}
            }
        }

        p.bump = (p.bump - dt * 2.5).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(w: &mut World, dt: f32, th: f32, br: f32, st: f32) {
        w.update(
            dt,
            Controls {
                throttle: th,
                brake: br,
                steer: st,
            },
        );
    }

    #[test]
    fn town_generation() {
        let w = World::new(DEFAULT_SEED);
        let count = |k: Kind| w.items.iter().filter(|i| i.kind == k).count();
        let (houses, trees, lamps, bushes) = (
            count(Kind::House),
            count(Kind::Tree),
            count(Kind::Lamp),
            count(Kind::Bush),
        );
        assert!(houses >= 40 && trees >= 40 && lamps >= 100, "houses={houses} trees={trees} lamps={lamps} bushes={bushes}");
        assert_eq!(w.items.len(), houses + trees + lamps + bushes);
    }

    #[test]
    fn acceleration_and_road() {
        let mut w = World::new(DEFAULT_SEED);
        w.player.x = 18.0;
        w.player.z = 0.0;
        w.player.heading = 0.0;
        w.player.speed = 0.0;
        let z0 = w.player.z;
        for _ in 0..180 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        assert!(w.player.speed > 8.0, "speed={}", w.player.speed);
        assert!(z0 - w.player.z > 15.0, "moved={}", z0 - w.player.z);
        assert!(w.player.on_road);
    }

    #[test]
    fn steering_lean_and_brake() {
        let mut w = World::new(DEFAULT_SEED);
        for _ in 0..180 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        let h0 = w.player.heading;
        for _ in 0..60 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 1.0);
        }
        let dh = (w.player.heading - h0).abs();
        assert!(dh > 0.5 && dh < 3.0, "dh={dh}");
        assert!(w.player.lean > 0.05, "lean={}", w.player.lean);
        let s0 = w.player.speed;
        for _ in 0..60 {
            step(&mut w, 1.0 / 60.0, 0.0, 1.0, 0.0);
        }
        assert!(w.player.speed < s0 * 0.5, "after brake {} (from {})", w.player.speed, s0);
        for _ in 0..120 {
            step(&mut w, 1.0 / 60.0, 0.0, 1.0, 0.0);
        }
        assert!(w.player.speed < -1.5 && w.player.speed >= -3.05, "reverse {}", w.player.speed);
    }

    #[test]
    fn grass_and_collision() {
        let mut w = World::new(DEFAULT_SEED);
        // 街区中心 (0,0) 是草地
        w.player.x = 0.0;
        w.player.z = 0.0;
        w.player.speed = 0.0;
        step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        assert!(!w.player.on_road);
        // 草地限速
        w.player.x = 0.0;
        w.player.z = 0.0;
        w.player.speed = 12.0;
        for _ in 0..120 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        assert!(w.player.speed < 6.5, "grass speed={}", w.player.speed);

        // 房屋碰撞：把车放进某个房子中心
        let house = *w.items.iter().find(|i| i.kind == Kind::House).unwrap();
        w.player.x = house.x;
        w.player.z = house.z;
        w.player.speed = 5.0;
        w.player.heading = 0.0;
        let col0 = w.player.collisions;
        step(&mut w, 1.0 / 60.0, 0.0, 0.0, 0.0);
        let pushed = ((w.player.x - house.x).powi(2) + (w.player.z - house.z).powi(2)).sqrt();
        assert!(pushed > 0.5, "pushed={pushed}");
        assert_eq!(w.player.collisions, col0 + 1);
    }

    #[test]
    fn boundary_wheel_pedal_and_determinism() {
        let mut w = World::new(DEFAULT_SEED);
        w.player.x = 92.0;
        w.player.z = 0.0;
        w.player.speed = 5.0;
        w.player.heading = PI / 2.0; // 朝 +X 撞边界
        for _ in 0..30 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        assert!(w.player.x.abs() <= WALL + 0.01, "x={}", w.player.x);
        assert!((w.player.x - WALL).abs() < 0.5, "应被边界拦住 x={}", w.player.x);

        w.player.x = 18.0;
        w.player.z = 0.0;
        w.player.heading = 0.0;
        w.player.speed = 0.0;
        w.player.wheel = 0.0;
        w.player.pedal = 0.0;
        for _ in 0..120 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        assert!(w.player.wheel > 20.0, "wheel={}", w.player.wheel);
        assert!(w.player.pedal > 10.0, "pedal={}", w.player.pedal);

        let a = World::new(DEFAULT_SEED);
        let b = World::new(DEFAULT_SEED);
        assert_eq!(a.items.len(), b.items.len());
        for (x, y) in a.items.iter().zip(b.items.iter()) {
            assert_eq!(x.kind, y.kind);
            assert_eq!(x.x, y.x);
            assert_eq!(x.z, y.z);
            assert_eq!(x.rot, y.rot);
        }
    }

    #[test]
    fn physics_is_fast() {
        let mut w = World::new(DEFAULT_SEED);
        let t0 = std::time::Instant::now();
        for _ in 0..36_000 {
            step(&mut w, 1.0 / 60.0, 1.0, 0.0, 0.0);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 36_000.0;
        assert!(ms < 0.1, "per-frame {ms} ms");
    }
}
