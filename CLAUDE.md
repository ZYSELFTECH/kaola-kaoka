# 考拉考卡

轻量、上手简单的 DIT 拷卡软件，主要服务 Sony FX5 素材。

## 功能范围

1. **拷卡**：把存储卡拷到一个或多个硬盘，拷完回读校验，生成 MHL 校验清单和报告。
2. **RAW 转静帧**：选一批 FX5 X-OCN 素材，每条自动导出一张原画质静帧（JPG，可选 DNG），不用手动打开剪辑软件。

## 已知事实（2026-11-22 调研）

- FX5 机内 RAW 是 X-OCN（LT / C1 / C2 三档），封装为 MXF。
- 拷贝和校验不挑格式；难点在 X-OCN 预览和元数据读取。没有找到开源的 X-OCN 解码器。
- 达芬奇 Resolve 21.0.4 是否支持 C1/C2：报道说法矛盾，未核实。
- 静帧路线 B（首选）：调用本机达芬奇自带的索尼 X-OCN 解码组件直接读原片，可出 DNG + JPG。只能自用，不能分发。需要达芬奇 21.0.4 以上（本机当时为 21.0.0）。
- 静帧路线 A（备选）：后台调用达芬奇脚本接口导入、取帧、导出 JPG/TIFF，出不了 DNG。
- 不接受代理文件抽帧，必须原始画质。

## 开源参考（MIT，可修改）

- SecureClone（macOS 原生）：https://github.com/tadekus/SecureClone
- Bandua（Windows + macOS）：https://github.com/tetsujin28/bandua
- ascmhl（ASC 官方 MHL 组件，最成熟）：https://github.com/ascmitc/mhl
- SecureClone / Bandua 都是 2026-11 新发布、几乎无人使用，核心拷贝校验逻辑必须先审代码、再用样例跑通才能采用。

## 已定（2026-11-22）

- 考拉考卡本身做成轻量的开源软件。
- 先只做 Mac 端，Windows 以后再说。
- 先做拷卡；RAW 转静帧以后再做。
- 基于 Bandua 改。拷出来摊平（所有片段文件放同一文件夹）；通常只拷到 1 个目标；第一版整卡拷，不做单条勾选。
- 校验三档：快速（默认，数据过 1 遍）、严谨（回读校验）、补校验（事后对已拷文件夹跑）。
- 重复素材：默认提醒，由用户选「跳过重复的」或「全部重新拷」；设置里可开「只拷新增」自动跳过重复。旧文件永不覆盖。
- 界面照 insblocks 风格（浅色、冷灰底、橙色只用于主按钮和进度），中文。

## Bandua 代码审查（2026-11-22，v0.2.0，提交 79e7537）

- 技术栈：Rust 核心（core/，约 2800 行）+ Tauri 2 桌面壳 + 纯 HTML/JS 界面（ui/，无 npm）。MIT。
- 核心做对了：一次读卡写多盘、边拷边算 xxHash64；先写 .bandua-part，全部校验通过才改正式名，否则标 .HASH_ERREUR；sync_all 落盘后绕过系统缓存回读每个副本；可选第二次读卡查读卡器不稳；拷贝前后检查源文件是否变化；保留修改时间；有故障模拟测试。
- 不足：全程串行（读卡→写→逐盘回读→再读卡，盘与盘之间不并行），大卡慢；任一目标盘写失败会让该文件在所有盘上都失败，没有坏盘隔离；同一物理盘上多个目标时剩余空间没合算；不拷空文件夹；MHL 是 1.1 旧版，不是 ASC MHL v2；界面只有法/英/西；未签名；作者自己尚未在真实卡上测试，索尼卡从未测过。
- 索尼识别：路径含 XDROOT / M4ROOT / PRIVATE 判为 Sony，MXF 一个文件算一个片段，XML 附属文件照拷但不列。

## 待定

- 基于 Bandua 改，还是只借用组件自己写核心（等代码审查结论）。
- 静帧默认取哪一帧（中间帧 / 第一帧 / 指定秒数）；是否同时出 DNG 和 JPG。
- 需要真实 FX5 样片验证解码和元数据读取。

## 开发

- 代码基于 Bandua v0.2.0（提交 79e7537，保留了原作者的 git 历史）。远程仓库叫 `upstream`，推送已禁用。我们的改动在 `kaola-v1` 分支；`main` 保持 Bandua 原样。Bandua 原作者的工作说明存档在 `docs/upstream-bandua-CLAUDE.md`，那是写给原作者的，不适用于本项目。
- Rust 装在 `~/.cargo`（用前 `export PATH="$HOME/.cargo/bin:$PATH"`）。引擎测试：`cargo test -p bandua-core`。
- 样例卡：`python3 -I testdata/make_sample_cards.py`，生成到 `testdata/cards/`（不进 git）。`A001TEST` 仿 FX5 卡结构，`A7_MIXED` 仿索尼微单照片 + 视频卡。内容是随机数据，不含任何真实素材。
- 界面：`ui/index.html` + `style.css` + `strings.js`（中文文字）+ `app.js`（界面逻辑）+ `demo.js`（演示后端）。在普通浏览器里打开时自动用演示后端，左下角有「演示控制」可切换场景；在 App 里时会用真后端（阶段三接入）。预览：`.claude/launch.json` 里的 `kaola-ui-demo`。
- 设计数值来自 insblocks：`insblocks/Apps/InsBlocksMac/Design/DesignSystem.swift`、`insblocks/docs/UI-design.md`。数据之间用全角空白（U+2003）分隔，不用「·」。

## 规则

- 测试真实存储卡时只用已备份的素材，绝不格式化卡。
