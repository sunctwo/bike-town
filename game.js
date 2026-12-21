// 小镇骑行 —— Three.js 渲染层
// 游戏核心（物理/小镇生成/碰撞）由 bike_town.wasm (Rust no_std, 3.4KB) 提供
import * as THREE from './three.module.min.js';

const loadingEl = document.getElementById('loading');
const helpEl = document.getElementById('help');
const spdEl = document.getElementById('spd');
const odoEl = document.getElementById('odo');
const statusEl = document.getElementById('status');
const toastEl = document.getElementById('toast');

// ---------------- 加载 WASM ----------------
let wasm, state, layout;
try {
  const { instance } = await WebAssembly.instantiateStreaming(fetch('bike_town.wasm'), {});
  wasm = instance.exports;
  wasm.init(7);
  state = new Float32Array(wasm.memory.buffer, wasm.state_ptr(), 11);
  layout = new Float32Array(wasm.memory.buffer, wasm.layout_ptr(), wasm.layout_len() * 8);
} catch (e) {
  loadingEl.textContent = '❌ WASM 加载失败：' + e.message;
  throw e;
}

// ---------------- 渲染器 / 场景 ----------------
let renderer;
try {
  renderer = new THREE.WebGLRenderer({ antialias: true });
} catch (e) {
  loadingEl.textContent = '❌ 此浏览器无法创建 WebGL 上下文，请换用 Chrome / Edge / Safari';
  throw e;
}
renderer.setSize(innerWidth, innerHeight);
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
document.body.appendChild(renderer.domElement);

const scene = new THREE.Scene();
scene.background = new THREE.Color(0x9fd0f5);
scene.fog = new THREE.Fog(0xbfe0f7, 130, 340);

const camera = new THREE.PerspectiveCamera(62, innerWidth / innerHeight, 0.1, 500);

addEventListener('resize', () => {
  camera.aspect = innerWidth / innerHeight;
  camera.updateProjectionMatrix();
  renderer.setSize(innerWidth, innerHeight);
});

// ---------------- 光照 ----------------
scene.add(new THREE.HemisphereLight(0xcfe5ff, 0x6a9a55, 0.85));
const sun = new THREE.DirectionalLight(0xfff2d8, 1.7);
sun.castShadow = true;
sun.shadow.mapSize.set(2048, 2048);
sun.shadow.camera.left = -60; sun.shadow.camera.right = 60;
sun.shadow.camera.top = 60; sun.shadow.camera.bottom = -60;
sun.shadow.camera.near = 1; sun.shadow.camera.far = 160;
sun.shadow.bias = -0.0004;
scene.add(sun, sun.target);

// ---------------- 材质与调色板 ----------------
const mat = (c, opt = {}) => new THREE.MeshLambertMaterial({ color: c, ...opt });
const WALLS = [0xf2e3c6, 0xe0b0b8, 0xbfd1e0, 0xd98e73, 0xc7d6b0, 0xefe6da];
const ROOFS = [0x9a4a3a, 0x5e6b54, 0x4a5a78, 0x6b5b8c, 0x8a6a3a, 0x54646e];
const TREE_G = [0x4c8a4f, 0x3b6e3f, 0xc9a24b];

const dummy = new THREE.Object3D();
const tmpColor = new THREE.Color();

function makeInstanced(geo, mtl, transforms) {
  // transforms: [{pos, rotY, scale, color}]
  const m = new THREE.InstancedMesh(geo, mtl, transforms.length);
  transforms.forEach((t, i) => {
    dummy.position.set(t.pos[0], t.pos[1], t.pos[2]);
    dummy.rotation.set(t.rotX || 0, t.rotY || 0, t.rotZ || 0);
    dummy.scale.set(t.scale[0], t.scale[1], t.scale[2]);
    dummy.updateMatrix();
    m.setMatrixAt(i, dummy.matrix);
    if (t.color !== undefined) m.setColorAt(i, tmpColor.set(t.color));
  });
  m.castShadow = true; m.receiveShadow = true;
  if (m.instanceColor) m.instanceColor.needsUpdate = true;
  return m;
}

// ---------------- 地面 / 道路 ----------------
const HALF = 90, PITCH = 36, ROAD = 8, WALL = HALF + 3.5;

const ground = new THREE.Mesh(new THREE.PlaneGeometry(320, 320), mat(0x7cb65b));
ground.rotation.x = -Math.PI / 2;
ground.receiveShadow = true;
scene.add(ground);

const roadMtl = mat(0x84878b);
for (let k = 0; k <= 5; k++) {
  const l = -HALF + PITCH * k;
  const len = WALL * 2;
  for (const horizontal of [true, false]) {
    const r = new THREE.Mesh(new THREE.PlaneGeometry(horizontal ? len : ROAD, horizontal ? ROAD : len), roadMtl);
    r.rotation.x = -Math.PI / 2;
    r.position.set(horizontal ? 0 : l, 0.02, horizontal ? l : 0);
    r.receiveShadow = true;
    scene.add(r);
  }
}

// 道路中线虚线（instanced）
{
  const dashes = [];
  for (let k = 0; k <= 5; k++) {
    const l = -HALF + PITCH * k;
    for (let p = -WALL + 3; p <= WALL - 3; p += 6) {
      dashes.push({ pos: [p, 0.045, l], scale: [1.8, 1, 0.26] });   // 横路：沿 X 分布
      dashes.push({ pos: [l, 0.045, p], scale: [0.26, 1, 1.8] });   // 竖路：沿 Z 分布
    }
  }
  const dm = new THREE.InstancedMesh(
    new THREE.PlaneGeometry(1, 1), new THREE.MeshBasicMaterial({ color: 0xf5f0dc }), dashes.length);
  dashes.forEach((d, i) => {
    dummy.position.set(d.pos[0], d.pos[1], d.pos[2]);
    dummy.rotation.set(-Math.PI / 2, 0, 0);
    dummy.scale.set(d.scale[0], d.scale[1], d.scale[2]);
    dummy.updateMatrix();
    dm.setMatrixAt(i, dummy.matrix);
  });
  scene.add(dm);
}

// 边界围栏
{
  const fence = mat(0x8a6a42);
  const len = WALL * 2 + 0.6;
  [[0, -WALL, len, 1], [0, WALL, len, 1], [-WALL, 0, 1, len], [WALL, 0, 1, len]].forEach(([x, z, sx, sz]) => {
    const f = new THREE.Mesh(new THREE.BoxGeometry(sx, 1.1, sz), fence);
    f.position.set(x, 0.55, z);
    f.castShadow = f.receiveShadow = true;
    scene.add(f);
  });
}

// ---------------- 从 Rust 布局数据建小镇 ----------------
const houses = [], roofs = [], doors = [], windows = [];
const trunks = [], crownsBall = [], crownsCone = [], lamps = [], bushes = [];

for (let i = 0; i < layout.length; i += 8) {
  const t = layout[i], x = layout[i + 1], z = layout[i + 2];
  const rot = layout[i + 3], w = layout[i + 4], d = layout[i + 5], h = layout[i + 6], ex = layout[i + 7];
  if (t === 1) {
    const ci = ex | 0;
    houses.push({ pos: [x, h / 2, z], rotY: rot, scale: [w, h, d], color: WALLS[ci] });
    roofs.push({
      pos: [x, h + 1.1, z], rotY: rot + Math.PI / 4,
      scale: [Math.max(w, d) * 0.82, 2.2, Math.max(w, d) * 0.82], color: ROOFS[ci]
    });
    // 门与窗贴在局部 +Z 面（旋转后朝向街道）
    const s = Math.sin(rot), c = Math.cos(rot);
    const place = (px, py, pz, sx, sy, sz, color, arr) => {
      // 局部坐标 -> 世界
      arr.push({
        pos: [x + px * c + pz * s, py, z - px * s + pz * c],
        rotY: rot, scale: [sx, sy, sz], color
      });
    };
    place(0, 0.85, d / 2 + 0.06, 0.9, 1.7, 0.1, 0x5a3b2a, doors);
    place(-w / 4, 1.7, d / 2 + 0.06, 0.7, 0.8, 0.1, 0x9adce8, windows);
    place(w / 4, 1.7, d / 2 + 0.06, 0.7, 0.8, 0.1, 0x9adce8, windows);
  } else if (t === 2) {
    const trunkH = h * 0.55;
    trunks.push({ pos: [x, trunkH / 2, z], scale: [0.16, trunkH, 0.16], color: 0x7a5236 });
    const crown = { pos: [x, trunkH + h * 0.25, z], scale: [w, h * 0.5, w], color: TREE_G[ex | 0] };
    (ex | 0) === 2 ? crownsCone.push(crown) : crownsBall.push(crown);
  } else if (t === 3) {
    lamps.push({ pos: [x, h / 2, z], scale: [0.09, h, 0.09] });
    lamps.push({ pos: [x, h + 0.12, z], scale: [0.22, 0.3, 0.22], color: 0xfff2b0, noShadow: true });
  } else if (t === 4) {
    bushes.push({ pos: [x, 0.35, z], scale: [1.0, 0.7, 1.0], color: 0x5e8f4a });
  }
}

scene.add(makeInstanced(new THREE.BoxGeometry(1, 1, 1), mat(0xffffff), houses));
scene.add(makeInstanced(new THREE.ConeGeometry(1, 1, 4), mat(0xffffff), roofs));
scene.add(makeInstanced(new THREE.BoxGeometry(1, 1, 1), mat(0xffffff), doors));
scene.add(makeInstanced(new THREE.BoxGeometry(1, 1, 1), mat(0xffffff), windows));
scene.add(makeInstanced(new THREE.CylinderGeometry(1, 1, 1, 6), mat(0xffffff), trunks));
scene.add(makeInstanced(new THREE.SphereGeometry(1, 8, 6), mat(0xffffff), crownsBall));
scene.add(makeInstanced(new THREE.ConeGeometry(1, 1, 7), mat(0xffffff), crownsCone));
const lampMeshes = makeInstanced(new THREE.CylinderGeometry(1, 1, 1, 6), mat(0x3d4450), lamps);
lampMeshes.castShadow = false;
scene.add(lampMeshes);
scene.add(makeInstanced(new THREE.SphereGeometry(1, 7, 5), mat(0xffffff), bushes));

// 云
{
  const clouds = [];
  for (let i = 0; i < 9; i++) {
    const cx = (Math.random() - 0.5) * 500, cz = (Math.random() - 0.5) * 500;
    const cy = 42 + Math.random() * 22;
    for (let j = 0; j < 3; j++) {
      clouds.push({
        pos: [cx + (j - 1) * 7, cy + (Math.random() - 0.5) * 2, cz + (Math.random() - 0.5) * 6],
        scale: [9 + Math.random() * 7, 3 + Math.random() * 1.5, 6 + Math.random() * 4]
      });
    }
  }
  const cm = makeInstanced(new THREE.SphereGeometry(1, 7, 5),
    new THREE.MeshLambertMaterial({ color: 0xffffff }), clouds);
  cm.castShadow = false; cm.receiveShadow = false;
  scene.add(cm);
}

// ---------------- 自行车 + 小孩 ----------------
const bike = new THREE.Group();
scene.add(bike);

const cFrame = mat(0xd94f3d), cDark = mat(0x2b2b2b), cSkin = mat(0xe8b08e),
      cShirt = mat(0x3e7bd6), cPant = mat(0x35415a), cTire = mat(0x222222);

function add(parent, geo, mtl, pos, rot, scale, shadow = true) {
  const m = new THREE.Mesh(geo, mtl);
  m.position.set(...pos);
  if (rot) m.rotation.set(...rot);
  if (scale) m.scale.set(...scale);
  m.castShadow = shadow;
  parent.add(m);
  return m;
}

// 车轮（后 z=+0.55 / 前 z=-0.55）
function wheelMesh() {
  const g = new THREE.Group();
  // 车轮沿 Z 滚动 → 轮平面须为 YZ 平面（Torus 默认在 XY 平面，绕 Y 转 90°）
  const tire = add(g, new THREE.TorusGeometry(0.34, 0.045, 8, 18), cTire, [0, 0, 0]);
  tire.rotation.y = Math.PI / 2;
  add(g, new THREE.BoxGeometry(0.02, 0.03, 0.62), cDark, [0, 0, 0]);   // 辐条1（沿 Z）
  add(g, new THREE.BoxGeometry(0.02, 0.62, 0.02), cDark, [0, 0, 0]);   // 辐条2（沿 Y）
  add(g, new THREE.CylinderGeometry(0.04, 0.04, 0.11, 8), cDark, [0, 0, 0], [0, 0, Math.PI / 2]); // 轮轴（沿 X）
  return g;
}
const wheelR = wheelMesh(); wheelR.position.set(0, 0.34, 0.55); bike.add(wheelR);
// 前轮组（可转向）
const front = new THREE.Group(); front.position.set(0, 0.34, -0.55); bike.add(front);
const wheelF = wheelMesh(); front.add(wheelF);

// 车架
add(bike, new THREE.BoxGeometry(0.05, 0.06, 1.1), cFrame, [0, 0.52, 0.02], [Math.PI / 2 - 0.12, 0, 0]); // 主梁
add(bike, new THREE.CylinderGeometry(0.028, 0.028, 0.5, 6), cFrame, [0, 0.62, 0.3]);                    // 座管
add(bike, new THREE.CylinderGeometry(0.03, 0.03, 0.62, 6), cFrame, [0, 0.62, -0.5], [0.28, 0, 0]);      // 头管
add(bike, new THREE.BoxGeometry(0.44, 0.045, 0.045), cDark, [0, 0.95, -0.52]);                          // 车把
add(bike, new THREE.CylinderGeometry(0.035, 0.035, 0.14, 6), cDark, [0.21, 0.95, -0.52], [0, 0, Math.PI / 2]);
add(bike, new THREE.CylinderGeometry(0.035, 0.035, 0.14, 6), cDark, [-0.21, 0.95, -0.52], [0, 0, Math.PI / 2]);
add(bike, new THREE.BoxGeometry(0.22, 0.05, 0.32), mat(0x4a3a30), [0, 0.9, 0.3]);                       // 车座
// 曲柄（中轴：group 原点放在轴心处，旋转才对准）
add(bike, new THREE.CylinderGeometry(0.05, 0.05, 0.08, 8), cDark, [0, 0.34, 0.02], [Math.PI / 2, 0, 0]);
const crankL = new THREE.Group(), crankR = new THREE.Group();
crankL.position.set(0, 0.34, 0.02);
crankR.position.set(0, 0.34, 0.02);
bike.add(crankL, crankR);
add(crankL, new THREE.BoxGeometry(0.03, 0.34, 0.03), cDark, [0.12, 0, 0]);
add(crankR, new THREE.BoxGeometry(0.03, 0.34, 0.03), cDark, [-0.12, 0, 0]);
add(crankL, new THREE.BoxGeometry(0.11, 0.025, 0.2), mat(0x555a60), [0.13, 0.17, 0]);
add(crankR, new THREE.BoxGeometry(0.11, 0.025, 0.2), mat(0x555a60), [-0.13, -0.17, 0]);

// 小孩
add(bike, new THREE.SphereGeometry(0.15, 10, 8), cSkin, [0, 1.28, 0.16]);                                // 头
const helmet = add(bike, new THREE.SphereGeometry(0.17, 10, 8, 0, Math.PI * 2, 0, Math.PI / 2), mat(0xe04545), [0, 1.3, 0.16]);
helmet.scale.y = 0.85;
add(bike, new THREE.BoxGeometry(0.26, 0.42, 0.18), cShirt, [0, 1.0, 0.22], [0.3, 0, 0]);                // 躯干（前倾）

// 四肢：每帧从关节指向目标（圆柱 height=1，原点在中部）
function makeLimb(r, mtl) {
  const m = new THREE.Mesh(new THREE.CylinderGeometry(r, r, 1, 6), mtl);
  m.castShadow = true;
  bike.add(m);
  return m;
}
const armL = makeLimb(0.035, cShirt), armR = makeLimb(0.035, cShirt);
const thighL = makeLimb(0.05, cPant), thighR = makeLimb(0.05, cPant);
const calfL = makeLimb(0.04, cSkin), calfR = makeLimb(0.04, cSkin);
const footL = makeLimb(0.045, mat(0xe05a4a)), footR = makeLimb(0.045, mat(0xe05a4a)); // 鞋

const UP = new THREE.Vector3(0, 1, 0);
const _v1 = new THREE.Vector3(), _v2 = new THREE.Vector3(), _v3 = new THREE.Vector3();

function pointLimb(mesh, ax, ay, az, bx, by, bz) {
  _v1.set(bx - ax, by - ay, bz - az);
  const len = Math.max(_v1.length(), 0.01);
  mesh.position.set((ax + bx) / 2, (ay + by) / 2, (az + bz) / 2);
  mesh.quaternion.setFromUnitVectors(UP, _v1.normalize());
  mesh.scale.set(1, len, 1);
}

// 两段腿 IK：膝盖朝车头方向弯
function legIK(thigh, calf, shoe, hip, foot, L) {
  _v1.set(foot[0] - hip[0], foot[1] - hip[1], foot[2] - hip[2]);
  let dist = _v1.length();
  const maxD = 2 * L - 0.03;
  if (dist > maxD) { _v1.multiplyScalar(maxD / dist); dist = maxD; }
  dist = Math.max(dist, 0.1);
  _v2.copy(_v1).normalize();
  const a = (L * L - L * L + dist * dist) / (2 * dist);
  const h = Math.sqrt(Math.max(0.0001, L * L - a * a));
  // 膝盖朝车头方向（局部 -Z）弯曲：取与腿垂直且 z 分量为负的偏移方向
  _v3.set(1, 0, 0).cross(_v2);
  if (_v3.z > 0) _v3.negate();
  if (_v3.lengthSq() < 1e-6) _v3.set(0, 0, -1);
  _v3.normalize();
  const kx = hip[0] + _v2.x * a + _v3.x * h,
        ky = hip[1] + _v2.y * a + _v3.y * h,
        kz = hip[2] + _v2.z * a + _v3.z * h;
  pointLimb(thigh, hip[0], hip[1], hip[2], kx, ky, kz);
  pointLimb(calf, kx, ky, kz, foot[0], foot[1], foot[2]);
  pointLimb(shoe, foot[0], foot[1] - 0.04, foot[2], foot[0], foot[1] + 0.02, foot[2] + 0.1);
}

// ---------------- 输入 ----------------
const keys = {};
const KEYMAP = { w: 'up', arrowup: 'up', s: 'down', arrowdown: 'down', a: 'left', arrowleft: 'left', d: 'right', arrowright: 'right' };
addEventListener('keydown', e => {
  const k = e.key.toLowerCase();
  if (KEYMAP[k]) { keys[KEYMAP[k]] = true; e.preventDefault(); }
  if (k === 'r') { wasm.init(7); }
  if (keys.up || keys.down) helpEl.style.opacity = 0;
});
addEventListener('keyup', e => {
  const k = e.key.toLowerCase();
  if (KEYMAP[k]) keys[KEYMAP[k]] = false;
});
// 触屏
const isTouch = 'ontouchstart' in window;
if (isTouch) ['btnL', 'btnR', 'btnGo', 'btnBrake'].forEach(id => {
  document.getElementById(id).style.display = 'flex';
});
[['btnL', 'left'], ['btnR', 'right'], ['btnGo', 'up'], ['btnBrake', 'down']].forEach(([id, k]) => {
  const el = document.getElementById(id);
  el.addEventListener('pointerdown', e => { keys[k] = true; e.preventDefault(); helpEl.style.opacity = 0; });
  el.addEventListener('pointerup', () => keys[k] = false);
  el.addEventListener('pointerleave', () => keys[k] = false);
});

let toastT = 0;
function toast(msg) {
  toastEl.textContent = msg;
  toastEl.style.opacity = 1;
  toastT = 1.6;
}

// ---------------- 主循环 ----------------
const camPos = new THREE.Vector3(0, 3, 6);
const camLook = new THREE.Vector3();
let lastStatus = '';
let fovCur = 62;

loadingEl.style.opacity = 0;
setTimeout(() => loadingEl.remove(), 500);
setTimeout(() => { helpEl.style.opacity = 0; }, 7000);

let prevT = performance.now();
let shownCollisions = 0;

function animate() {
  requestAnimationFrame(animate);
  const now = performance.now();
  const dt = Math.min((now - prevT) / 1000, 0.05);
  prevT = now;

  // 输入 -> Rust 物理更新
  const throttle = keys.up ? 1 : 0;
  const brake = keys.down ? 1 : 0;
  const steer = (keys.right ? 1 : 0) - (keys.left ? 1 : 0);
  wasm.update(dt, throttle, brake, steer);

  // 读状态: [x, z, heading, speed, lean, pedal, wheel, bump, on_road, collisions, odo]
  const [x, z, heading, speed, lean, pedal, wheelRot, bump, onRoad, collisions, odo] = state;

  // 车体
  bike.position.set(x, 0, z);
  bike.rotation.y = -heading;
  bike.rotation.z = lean;              // 侧倾
  const jitter = bump * 0.06;
  bike.position.y = (1 - onRoad) * 0.03 * Math.sin(now * 0.05) + (Math.random() - 0.5) * jitter;
  bike.rotation.x = (1 - onRoad) * Math.sin(now * 0.04) * 0.02;

  // 车轮 / 曲柄
  wheelR.rotation.x = -wheelRot;
  wheelF.rotation.x = -wheelRot;
  front.rotation.y = -steer * 0.38;
  crankL.rotation.x = -pedal * 0.5;
  crankR.rotation.x = -pedal * 0.5;

  // 腿 / 手 IK（局部坐标）
  const ph = pedal * 0.5;
  const r = 0.17, cy = 0.34, cz = 0.02;
  const fL = [0.13, cy - r * Math.cos(ph), cz + r * Math.sin(ph)];
  const fR = [-0.13, cy - r * Math.cos(ph + Math.PI), cz + r * Math.sin(ph + Math.PI)];
  legIK(thighL, calfL, footL, [0.13, 0.84, 0.32], fL, 0.37);
  legIK(thighR, calfR, footR, [-0.13, 0.84, 0.32], fR, 0.37);
  pointLimb(armL, 0.14, 1.14, 0.24, 0.19, 0.97, -0.5);
  pointLimb(armR, -0.14, 1.14, 0.24, -0.19, 0.97, -0.5);

  // 相机：跟随 + 速度 FOV + 碰撞抖动
  const back = 5.2 + speed * 0.12, hgt = 2.5 + speed * 0.05;
  _v1.set(x + Math.sin(heading) * back, hgt, z + Math.cos(heading) * back);
  camPos.lerp(_v1, 1 - Math.exp(-dt * 4.5));
  camera.position.copy(camPos);
  if (bump > 0.02) {
    camera.position.x += (Math.random() - 0.5) * bump * 0.3;
    camera.position.y += (Math.random() - 0.5) * bump * 0.2;
  }
  camLook.lerp(_v2.set(x - Math.sin(heading) * 4, 1.1, z + Math.cos(heading) * 4), 1 - Math.exp(-dt * 6));
  camera.lookAt(camLook);
  const fovT = 62 + Math.abs(speed) * 0.9;
  fovCur += (fovT - fovCur) * dt * 4;
  camera.fov = fovCur;
  camera.updateProjectionMatrix();

  // 太阳跟随
  sun.position.set(x + 35, 55, z + 22);
  sun.target.position.set(x, 0, z);

  // HUD
  spdEl.textContent = Math.round(Math.abs(speed) * 3.6);
  odoEl.textContent = '里程 ' + Math.round(odo) + ' m';
  const st = onRoad > 0.5 ? '🛣️ 柏油路' : '🌿 草地（慢且颠）';
  if (st !== lastStatus) { statusEl.textContent = st; lastStatus = st; }
  if (toastT > 0) { toastT -= dt; if (toastT <= 0) toastEl.style.opacity = 0; }
  if (collisions > shownCollisions) {
    shownCollisions = collisions;
    toast('💥 撞上了！小心骑行～');
  }

  renderer.render(scene, camera);
}
animate();
