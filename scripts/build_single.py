#!/usr/bin/env python3
"""把整个游戏打包成单个 HTML 文件（双击 file:// 即玩，无需服务器）。

内嵌策略：
- bike_town.wasm  → base64 内嵌进 game 代码，WebAssembly.instantiate(bytes)
- three.module.min.js → importmap 的 data:text/javascript;base64 URI 注入
- game.js / CSS   → 原文内嵌进 <script type="module"> / <style>

用法: python3 scripts/build_single.py  → 生成 dist/bike-town.html
"""
import base64
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent

html = (ROOT / 'index.html').read_text(encoding='utf-8')
game = (ROOT / 'game.js').read_text(encoding='utf-8')
three_b64 = base64.b64encode((ROOT / 'three.module.min.js').read_bytes()).decode()
wasm_b64 = base64.b64encode((ROOT / 'bike_town.wasm').read_bytes()).decode()

# 1) wasm 加载从 fetch 换成内嵌字节
old_load = "await WebAssembly.instantiateStreaming(fetch('bike_town.wasm'), {})"
assert old_load in game, 'game.js 的 wasm 加载段不匹配，请检查源码'
game = game.replace(old_load, 'await WebAssembly.instantiate(WASM_BYTES, {})')

# 2) 组装单文件 HTML
inject = (
    '<script type="importmap">\n'
    '{"imports": {"three": "data:text/javascript;base64,' + three_b64 + '"}}\n'
    '</script>\n'
    '<script type="module">\n'
    'const WASM_BYTES = Uint8Array.from(atob("' + wasm_b64 + '"), c => c.charCodeAt(0));\n'
    + game +
    '\n</script>'
)
old_script = '<script type="module" src="game.js"></script>'
assert old_script in html
out = html.replace(old_script, inject)

dist = ROOT / 'dist'
dist.mkdir(exist_ok=True)
target = dist / 'bike-town.html'
target.write_text(out, encoding='utf-8')
size = target.stat().st_size
print(f'✅ 生成 {target}  ({size/1024:.0f} KB, gzip 后预计 ~{size//1024//6} KB)')
