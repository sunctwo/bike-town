# 🚲 小镇骑行 —— Rust(WASM) + Three.js 3D 游戏

一个小孩骑着自行车在小镇里兜风的 3D 游戏。**全部资产程序化生成，零图片素材**，整个游戏总大小不到 1 MB——离 10 MB 的目标还差一个数量级。

| 骑行中（42 km/h） | 转弯撞房进草地（限速 5 km/h） |
|---|---|
| ![](screenshots/riding.png) | ![](screenshots/turning.png) |

📦 测试报告见 [TESTS.md](TESTS.md)（WASM 核心 15 项断言全通过 + 4 个已修复 bug 的记录）。

## 运行

**方式一（推荐）：单文件版，双击即玩**

`dist/bike-town.html`（≈900 KB）已内嵌 three.js / 游戏代码 / WASM，双击用浏览器打开即可，无需服务器。重新生成：`python3 scripts/build_single.py`

**方式二：多文件版，走 HTTP**

```bash
cd bike-town
python3 -m http.server 8080
# 浏览器打开 http://localhost:8080
```

## 操作

| 按键 | 功能 |
|---|---|
| `W` / `↑` | 踩踏板加速 |
| `S` / `↓` | 刹车 / 倒车 |
| `A` `D` / `←` `→` | 转向 |
| `R` | 回到出生路口 |
| 触屏设备 | 屏幕左右下角的虚拟按钮 |

柏油路上最高约 47 km/h；骑上草地会又慢又颠；撞房子、撞树会弹回来并震动镜头。

## 架构

```
┌──────────────────────────┐        ┌────────────────────────────┐
│  bike_town.wasm  (3.4KB) │        │  three.module.min.js (655K)│
│  Rust no_std, 零依赖     │        │  game.js (~25KB)           │
│                          │        │                            │
│  · 小镇程序化生成(Seed)  │  ───→  │  · InstancedMesh 场景搭建  │
│  · 自行车物理/碰撞/道路  │  state │  · 小孩+自行车骨骼动画(IK) │
│  · 快速 sin/cos/sqrt    │ ←───   │  · 第三人称镜头/HUD/输入   │
└──────────────────────────┘ inputs └────────────────────────────┘
```

- **Rust 侧**（`#[no_mangle] extern "C"`，不用 wasm-bindgen）：`init(seed)` 生成小镇布局；`update(dt, throttle, brake, steer)` 每帧更新自行车运动学、碰撞检测（房屋 AABB / 树·灯圆柱 / 世界边界）、路面判定。状态以 11 个 f32 通过 `state_ptr()` 暴露，JS 用 `Float32Array` 视图零拷贝读取。
- **Three.js 侧**：读取布局数据后用 `InstancedMesh` 一次画完约 1200 个物件（房屋/屋顶/门窗/树/路灯/灌木/路面虚线/云），draw call 只有 15 个左右；小孩的腿用两段 IK 绑到踏板曲柄上，随速度蹬踏。

## 体积账本（总计 ≈ 0.68 MB，未 gzip）

| 文件 | 大小 | gzip 后 |
|---|---|---|
| three.module.min.js | 655 KB | ≈ 165 KB |
| game.js | ≈ 25 KB | ≈ 6 KB |
| bike_town.wasm | **3.4 KB** | ≈ 1.7 KB |
| index.html | ≈ 4 KB | ≈ 1.5 KB |
| **合计** | **≈ 0.69 MB** | **≈ 0.17 MB** |

## 重新构建 WASM（可选）

```bash
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/bike_town.wasm .
```

`Cargo.toml` 里已开 `opt-level="z" + lto + panic="abort" + strip`，所以产物只有 4.4 KB。

## 运行测试

```bash
node test/test_wasm.mjs   # 15 项 WASM 物理断言，全过输出 15/15
```

## 10 MB 结论

Rust + Three.js 完全可以把 3D 游戏压进 10 MB——本项目连 1 MB 都不到。体积大头永远是美术素材（贴图/模型/音效），而 low-poly + 程序化生成的路线下，引擎本身（Three.js ≈ 0.65 MB）加游戏逻辑（WASM ≈ 3 KB）几乎没有重量。真要塞满 10 MB，得是高清贴图和多边形模型的 3A 式素材才做得到。
