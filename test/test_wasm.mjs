// WASM 游戏核心逻辑验证
import { readFileSync } from 'node:fs';

const { instance } = await WebAssembly.instantiate(readFileSync('/workspace/bike-town/bike_town.wasm'), {});
const w = instance.exports;
const results = [];
const check = (name, ok, detail = '') => results.push(`${ok ? '✅' : '❌'} ${name}${detail ? ' — ' + detail : ''}`);

w.init(7);
const state = new Float32Array(w.memory.buffer, w.state_ptr(), 11);
const layout = new Float32Array(w.memory.buffer, w.layout_ptr(), w.layout_len() * 8);

// 1. 布局生成
let houses = 0, trees = 0, lamps = 0, bushes = 0;
for (let i = 0; i < layout.length; i += 8) {
  const t = layout[i];
  if (t === 1) houses++; else if (t === 2) trees++; else if (t === 3) lamps++; else if (t === 4) bushes++;
}
check('小镇生成', houses >= 40 && trees >= 40 && lamps >= 100,
  `房子${houses} 树${trees} 灯${lamps} 灌木${bushes} 共${w.layout_len()}`);

// 2. 直线加速（路面：x=18 竖路）
const step = (dt, th, br, st) => w.update(dt, th, br, st);
state[0] = 18; state[1] = 0; state[2] = 0; state[3] = 0; // 出生在竖路 x=18
let z0 = state[1];
for (let i = 0; i < 180; i++) step(1 / 60, 1, 0, 0); // 3 秒油门
const spd = state[3], zMoved = z0 - state[1];
check('油门加速', spd > 8 && zMoved > 15, `速度 ${spd.toFixed(1)} m/s（${(spd * 3.6).toFixed(0)} km/h），3秒前进 ${zMoved.toFixed(1)} m`);
check('路面判定', state[8] === 1, `on_road=${state[8]}`);

// 3. 转向
const h0 = state[2];
for (let i = 0; i < 60; i++) step(1 / 60, 1, 0, 1);
const dh = Math.abs(state[2] - h0);
check('右转（heading 变化）', dh > 0.5 && dh < 3, `Δheading=${dh.toFixed(2)} rad`);
check('转弯侧倾', state[4] > 0.05, `lean=${state[4].toFixed(2)}`);

// 4. 刹车
const s0 = state[3];
for (let i = 0; i < 60; i++) step(1 / 60, 0, 1, 0);
check('刹车减速', state[3] < s0 * 0.5, `${s0.toFixed(1)} → ${state[3].toFixed(1)} m/s`);

// 5. 倒车
for (let i = 0; i < 120; i++) step(1 / 60, 0, 1, 0);
check('倒车', state[3] < -1.5 && state[3] >= -3.05, `speed=${state[3].toFixed(2)} m/s`);

// 6. 草地判定（街区中心 (0,0) 空地，四周房子在 ±6.6）
state[0] = 0; state[1] = 0; state[3] = 0;
step(1 / 60, 1, 0, 0);
check('草地判定', state[8] === 0, `(0,0) 街区中心 on_road=${state[8]}`);

// 7. 草地限速
state[0] = 0; state[1] = 0; state[3] = 12; // 假设从 12 m/s 冲进草地
for (let i = 0; i < 120; i++) step(1 / 60, 1, 0, 0);
check('草地限速', state[3] < 6.5, `2秒后速度 ${state[3].toFixed(1)} m/s（路面限 13）`);

// 8. 房屋碰撞：把车放进某个房子中心
let hx, hz;
for (let i = 0; i < layout.length; i += 8) {
  if (layout[i] === 1) { hx = layout[i + 1]; hz = layout[i + 2]; break; }
}
state[0] = hx; state[1] = hz; state[3] = 5; state[2] = 0;
const col0 = state[9];
step(1 / 60, 0, 0, 0);
const pushed = Math.hypot(state[0] - hx, state[1] - hz);
check('房屋碰撞弹开', pushed > 0.5, `推出距离 ${pushed.toFixed(2)} m，碰撞计数 ${(state[9] - col0).toFixed(0)}`);

// 9. 边界围墙
state[0] = 92; state[1] = 0; state[3] = 5; state[2] = 0;
for (let i = 0; i < 30; i++) step(1 / 60, 1, 0, 0);
check('世界边界', Math.abs(state[0]) <= 93.01, `x=${state[0].toFixed(2)}（限 ±93）`);

// 10. 车轮/踏板随速度转动
state[0] = 18; state[1] = 0; state[3] = 0; state[6] = 0; state[5] = 0;
for (let i = 0; i < 120; i++) step(1 / 60, 1, 0, 0);
check('车轮滚动', state[6] > 20, `wheel=${state[6].toFixed(1)} rad`);
check('踏板曲柄', state[5] > 10, `pedal=${state[5].toFixed(1)} rad`);

// 11. 大量帧性能
state[0] = 18; state[1] = 0; state[3] = 0;
const t0 = performance.now();
for (let i = 0; i < 36000; i++) step(1 / 60, 1, 0, 0); // 10 分钟模拟
const ms = (performance.now() - t0) / 36000;
check('物理性能', ms < 0.1, `单帧 ${ms.toFixed(3)} ms（60fps 预算 16.7ms）`);

// 12. 确定性：同 seed 布局一致
const len1 = w.layout_len();
w.init(7);
check('同 seed 确定性', w.layout_len() === len1, `重新 init 后布局数一致 ${w.layout_len()}`);

console.log(results.join('\n'));
const fails = results.filter(r => r.startsWith('❌')).length;
console.log(`\n${results.length - fails}/${results.length} 通过`);
process.exit(fails ? 1 : 0);
