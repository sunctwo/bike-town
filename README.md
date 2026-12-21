# 🚲 小镇骑行 —— 纯 Rust 原生 3D 版

> 分支：`rust-native`（孤立分支，与 `main` 的 WASM + Three.js 版本没有共同历史）
>
> 小孩骑着自行车在程序化小镇里兜风。**从物理、场景生成到 3D 渲染全部用 Rust 实现**，不依赖 Three.js / WebGL / WASM / GPU，单个可执行文件 **2.7 MB**（目标 20 MB 以内）。

| 柏油路骑行（46 km/h） | 转弯冲上草地（38 km/h，慢且颠） |
|---|---|
| ![](screenshots/ride.png) | ![](screenshots/turn.png) |
| 撞上房子弹回（CRASH 提示） | 出生路口 + 操作提示 |
| ![](screenshots/crash.png) | ![](screenshots/spawn.png) |

## 为什么另起一个分支

`main` 的方向是「Rust 只做 WASM 物理核心 + Three.js 负责全部渲染」，本质上渲染和交互仍然是一套 Web 前端工程。`rust-native` 把它改成：

- **全部用 Rust**：物理、小镇生成、相机、输入、HUD、3D 渲染器都在同一个 Rust 程序里；
- **不要 Three.js**：自己写了一个软件光栅化 3D 渲染器（三角形光栅化 + z-buffer + 平面阴影贴图 + 距离雾 + 天空渐变），不碰 WebGL/GPU；
- **20 MB 以内**：静态资源为零，release 可执行文件 2.7 MB，整个工作树不到 1 MB。

## 运行

需要 Rust 工具链（rustc 1.92 验证通过）。

```bash
cargo run --release
```

或者直接运行构建产物：

```bash
cargo build --release
./target/release/bike-town
```

窗口用 `winit` + `softbuffer` 显示（Linux 需要 X11/Wayland 桌面，macOS/Windows 直接运行），渲染本身不依赖 GPU。

### 操作

| 按键 | 功能 |
|---|---|
| `W` / `↑` | 踩踏板加速 |
| `S` / `↓` | 刹车 / 倒车 |
| `A` `D` / `←` `→` | 转向 |
| `R` | 回到出生路口 |
| `Esc` | 退出 |

柏油路最高约 47 km/h；骑上草地会又慢又颠；撞房子、树、路灯会弹回来并震动镜头。

### 无窗口模式（不需要显示器，方便截图 / 基准）

```bash
# 离线渲染一帧并保存 PNG
./target/release/bike-town --screenshot out.png --script ride

# 可选脚本：spawn（出生点+帮助）、ride（直线骑行）、turn（右转上草地）、crash（撞房子）
./target/release/bike-town --screenshot out.png --script crash --width 1280 --height 720 --seed 7

# 软件渲染性能基准（物理 + 渲染）
./target/release/bike-town --bench --frames 240
```

## 架构

```
src/main.rs    CLI 解析 / winit 窗口 / 键盘输入 / 无窗口截图与基准
src/game.rs    游戏循环、第三人称相机跟随、HUD 状态、演示脚本
src/world.rs   小镇程序化生成(Seed) / 骑行物理 / 碰撞（从 v0.1.0 的 Rust 核心移植）
src/scene.rs   静态场景网格 / 自行车+小孩动态网格(IK) / 2048² 地面阴影贴图
src/render.rs  软件 3D 渲染器：天空/地面逐像素求值、三角形光栅化、雾、HUD 点阵字
src/math.rs    Vec3 / 4x4 仿射矩阵
```

渲染管线（每帧）：

1. **背景与地面**：相机无 roll，逐行判断天空 / 地面。天空按仰角渐变整行填充；地面按视线与 `y=0` 求交，程序化判断柏油路 / 草地 / 中线虚线，叠加静物阴影贴图 + 自行车动态投影 + 距离雾，并直接写入 z-buffer 深度。
2. **静态小镇**：约 296 个布局物件（房子 / 屋顶 / 门窗 / 树 / 灌木 / 路灯）+ 围栏 + 云，启动时程序化生成约 1.4 万个三角形，按物件 AABB 做视锥剔除后送入光栅化器（背面剔除、近裁剪、重心坐标插值深度与雾）。
3. **自行车 + 小孩**：每帧在 Rust 里重建约 800 个三角形——车轮圆环+辐条、红色车架、曲柄踏板、两段 IK 的双腿、手臂、头部与红色头盔，随机体姿态（朝向/侧倾/草地颠簸/碰撞抖动）变换。
4. **HUD**：内置 5×7 点阵字库，绘制标题、速度表、路面状态、帮助卡和 `CRASH!` 提示；圆角半透明面板直接 alpha 混合到帧缓冲。

## 体积账本

| 项目 | 大小 |
|---|---|
| release 可执行文件（Linux x86_64，opt-level=3 + LTO + strip） | **2.7 MB**（2,763,368 字节） |
| 源码（6 个 `.rs`，约 3060 行） | ≈ 110 KB |
| 4 张 1024×640 截图 | ≈ 365 KB |
| 工作树（不含 `.git` 和 `target`） | ≈ 550 KB |
| **上限** | **20 MB** |

依赖只有 3 个 crate：`winit`（窗口/输入）、`softbuffer`（把帧缓冲送到屏幕）、`png`（离线截图编码）。渲染器、场景、物理、HUD 全部手写；没有 three.js、没有 WASM、没有图片/模型/字体素材。

## 测试

```bash
cargo test
```

共 7 项测试全部通过（`world::tests` 6 项 + 渲染冒烟 1 项）：

- 小镇布局生成数量、同 seed 确定性、296 个物件与 v0.1.0 一致；
- 油门加速、路面/草地判定、草地限速、转向与侧倾、刹车与倒车；
- 房屋碰撞推出与碰撞计数、世界边界、车轮/踏板随速度转动、物理性能；
- 渲染冒烟：384×240 离线渲染后检查天空/柏油路/草地/红色车体的像素分布。

性能（Linux 沙箱单核，1024×640，物理 + 软件渲染）：约 **11.9 ms/帧（≈84 fps）**；窗口内部分辨率最长边限制在 1280 左右，高分屏窗口自动降采样放大显示。
