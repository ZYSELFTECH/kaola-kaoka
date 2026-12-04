# 考拉考卡

轻量、上手简单的 DIT 拷卡软件，目标是兼容绝大部分相机素材（2026-12-05 用户明确：不是专为 FX5 打造）。目前真机实测过的只有 Sony FX5 和 A7S III。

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
- 基于 Bandua 改。拷出来摊平（所有片段文件放同一文件夹）；通常只拷到 1 个目标。2026-11-23 加了单条勾选：默认全选，可点单条、Shift 连选、按格式整组勾、全选／全不选；只勾了部分时引擎用 `only_items`，不拷「其他」文件，也不报未勾片段缺失。片段列表可切换按拍摄时间排或按格式分组（时间取主文件修改时间，`Item.time`）。
- 校验三档：快速（默认，数据过 1 遍）、严谨（回读校验）、补校验（事后对已拷文件夹跑）。
- 重复素材：默认提醒，由用户选「跳过重复的」或「全部重新拷」；设置里可开「只拷新增」自动跳过重复。旧文件永不覆盖。
- 拷什么（2026-12-05 定，设置里三选一）：**只拷素材**（默认）只拷视频、照片、音频，片段附属文件（索尼 M01.XML）和不认识的文件都不拷，报告里列出没拷的；**素材 + 其他文件** 即原来的做法（附属文件进 `_附属文件/`，不认识的进 `其他/`）；**整卡备份** 照卡原样整个复制（`Layout::Mirror`，含相机系统文件和空文件夹，素材不摊平，不查重、总是新建文件夹，界面上不能单条勾选）。引擎 `Job.extras`（默认 true，界面默认传 false）。为此加了「音频」类（`ItemKind::Audio`，wav/bwf/mp3/m4a/aac/flac/aif/aiff/ogg/opus，一个文件一条，WAV 从文件头读时长），分开放时进 `音频/`。用户说过：附属 XML 用不上、看着烦。
- 界面（2026-11-23 重新设计，设计稿 `design/index.html`）：浅色是冷灰底白面板；深色跟随 Mac 系统外观，中性黑灰、白字。层级靠一层比一层亮加柔和阴影，不靠边框。橙色 #FF6418 只用于主按钮、选中和进度，主按钮是亮橙＋细颗粒＋浅色描边＋外圈光晕；完成和校验用翠绿。Logo 是深色底上三张扇形叠放的存储卡（「白卡」配色，纯色无渐变），文件 `ui/img/logo.svg`。中文。

- 静帧（2026-11-25 定，分两部分）：
  1. 考拉考卡里单独一个「静帧」页面，只给 XAVC S / HS 这类 MP4 素材导出静帧；X-OCN 不支持（不能选）。按设置的秒数取帧（超出片长取最后一帧），导出 JPG 或 16 位 TIFF 二选一，颜色可选 Log 原样或套自己添加的 LUT（.cube）。默认存进这张卡的拷贝文件夹（`静帧/`），设置里可改成固定位置。解码用 ffmpeg，打包进 App。
  2. 以后做达芬奇插件：在时间线上打标记点，插件导出这些标记点的静帧（X-OCN 也靠它）。
  - 调研结果：ffmpeg 解不了 X-OCN；达芬奇里的索尼解码库 `libSonyRawDev.dylib` 无公开接口、许可不允许，不用。XAVC S（A7S III 样片，H.264 10 位 4:2:2，S-Log3）文件标记为全范围亮度，实测相符，照标记解码；索尼官方 LUT 和用户的 Signature LUT 都能正确套用；`-ss` 取帧精确到帧，4K 单张约 1 秒。

## Bandua 代码审查（2026-11-22，v0.2.0，提交 79e7537）

- 技术栈：Rust 核心（core/，约 2800 行）+ Tauri 2 桌面壳 + 纯 HTML/JS 界面（ui/，无 npm）。MIT。
- 核心做对了：一次读卡写多盘、边拷边算 xxHash64；先写 .bandua-part，全部校验通过才改正式名，否则标 .HASH_ERREUR；sync_all 落盘后绕过系统缓存回读每个副本；可选第二次读卡查读卡器不稳；拷贝前后检查源文件是否变化；保留修改时间；有故障模拟测试。
- 不足：全程串行（读卡→写→逐盘回读→再读卡，盘与盘之间不并行），大卡慢；任一目标盘写失败会让该文件在所有盘上都失败，没有坏盘隔离；同一物理盘上多个目标时剩余空间没合算；不拷空文件夹；MHL 是 1.1 旧版，不是 ASC MHL v2；界面只有法/英/西；未签名；作者自己尚未在真实卡上测试，索尼卡从未测过。
- 索尼识别：路径含 XDROOT / M4ROOT / PRIVATE 判为 Sony，MXF 一个文件算一个片段，XML 附属文件照拷但不列。

## 待定

- 需要真实 FX5 样片验证解码和元数据读取。

## 开发

- 代码基于 Bandua v0.2.0（提交 79e7537，保留了原作者的 git 历史）。Bandua 原仓库的远程叫 `upstream`，推送已禁用。我们的改动在 `kaola-v1` 分支，`main` 保持 Bandua 原样。我们自己的公开仓库是 https://github.com/ZYSELFTECH/kaola-kaoka（2026-12-05 建），远程叫 `origin`，本地 `kaola-v1` 推到那边的 `main`；用户在那里提 issue。下载包放 GitHub Releases（Apple 芯片、未签名，压缩包里附 ffmpeg 许可说明）。`.claude/launch.json` 含本机路径，不进 git。Bandua 原作者的工作说明存档在 `docs/upstream-bandua-CLAUDE.md`，那是写给原作者的，不适用于本项目。
- Rust 装在 `~/.cargo`（用前 `export PATH="$HOME/.cargo/bin:$PATH"`）。引擎包名 `kaola-core`，测试：`cargo test -p kaola-core`。
- 引擎结构（`core/src/`）：`card.rs` 读索尼 MEDIAPRO 认卡（`*_CINE/`、`XDROOT/`、`PRIVATE/M4ROOT/`，以及 FX5 录 XAVC 时放在卡根目录的 `M4ROOT/`，2026-11-23 真卡发现）；`plan.rs` 盘点文件（视频/照片/附属/缩略图/系统/其他）并决定拷贝路径（摊平、分流、重名加 `_2`）；`history.rs` 拷卡记录 `.kaola.json` 与查重；`naming.rs` 文件夹命名规则（界面预览在 `ui/app.js` 的 `renderName`，两边要一起改）；`lib.rs` 拷贝流程（快速/严谨两档、对账、补校验 `reverify_folder`）；`report.rs` MHL 1.1 + 网页报告；`still.rs` 导出静帧（调用 ffmpeg/ffprobe，`Tools::find` 依次找 `KAOLA_FFMPEG_DIR`、App 内、Homebrew、PATH；先写 `.名字.kaola-part` 再用硬链接改正式名，绝不覆盖，重名加 `_2`；片段的 `Item.stills` 标记能否导出，X-OCN 靠卡索引或 MXF 开头的 `videoCodec="X-OCN…"` 认出）；`tests.rs` 端到端测试。`hash.rs`、`rawio.rs` 来自 Bandua，未改。
- 拷贝安全规则（来自 Bandua，必须保持）：先写 `.kaola-part`，核对通过才改正式名，否则改成 `.校验失败`；严谨模式绕过系统缓存回读；拷贝前后检查卡上文件是否变化；旧文件永不覆盖。新增情况都要配故障模拟测试。落盘用 `rawio::flush_to_disk`：网络共享盘（SMB/NAS）不支持 Mac 的强制落盘（F_FULLFSYNC，报 os error 45），自动退回普通 fsync（2026-11-23 拷到 NAS时发现）。
- 拷贝文件夹最外层只放素材（2026-11-23 定）：视频片段的附属文件（如索尼 M01.XML）、MHL、报告、补校验报告、`.kaola.json` 都放 `_附属文件/`（英文界面 `_Extras/`）。MHL 里的路径相对 MHL 自己（`../xxx.mxf`）。旧版拷贝（这些文件在最外层）仍能查重、补校验、追加；追加时记录留在原处，新清单进 `_附属文件/`。
- 文件夹命名：设置里的模板，字段 `{日期}{短日期}{时间}{项目}{卡名}{卷号}{机型}`（也认英文名），空字段连同旁边的分隔符一起省掉，默认 `{日期}_{项目}_{卡名}`。命令行 `--name`。重名加 `_2`，引擎回报的 `folder_name` 是实际用的名字。
- 摊平只用于结构确定的素材：索尼目录里的片段、照片、单文件视频。RED .RDC、图像序列这类「一条片段是一个文件夹」的保留片段文件夹。不认识的文件一律拷到「其他/」，保留卡上路径。
- 命令行：`target/debug/kaola-cli <卡> <目标> [--verify fast|full] [--only video|photo|audio] [--footage-only] [--layout flat|mirror] [--skip-duplicates] [--json]`，以及 `--scan <卡>`、`--check-dups <卡> <目标>`、`--reverify <拷贝文件夹>`、`--stills <卡或文件夹> <输出文件夹> [--at 秒] [--format jpg|tiff] [--lut x.cube] [--items id,id] [--json] [--events]`。静帧文件名 `片段名_秒数s.jpg`，超出片长时取最后一帧、秒数写实际时间。静帧测试用 ffmpeg 当场生成 ProRes 样片，找不到 ffmpeg 会跳过（输出里有提示）。样例输出放 `testdata/out/`（不进 git），预览用 `.claude/launch.json` 里的 `kaola-report-preview`。
- 速度实测（2026-11-22，真卡 A001C2UL 13.85 GB → 内置硬盘，快速模式，各 4 次）：轮流读写平均约 268 MB/s，读写同时进行约 277 MB/s。瓶颈是读卡器：单独读只有 235–255 MB/s（CFexpress A 正常 700–800 MB/s，读卡器可能接在 5 Gb/s 的口上）。
- 拷到 NAS（2026-11-27）：真卡 A005CLSK 只有 66–70 MB/s。原因是读写轮流进行，时间相加（读卡 250 + 写 NAS 102 → 约 72）。NAS 写入上限约 102–108 MB/s（开不开缓存只差 5%），像是 NAS 那端为千兆，Mac 这边是 USB 2.5G 网卡（en7）。已改成读写同时进行（`copy_and_verify_inner`：读卡线程读块，当前线程算校验码并写盘，`PIPE_BLOCKS` 块预读）：NAS→NAS 65→81 MB/s，本机→NAS 96→99 MB/s；拷卡到 NAS 预计接近 100 MB/s，要更快只能把 NAS 那端换成 2.5G。写入仍关缓存（F_NOCACHE），严谨模式回读才可靠。故障测试：`write_failure_mid_file_stops_the_reader`、`cancel_mid_file_and_big_files_copy_exactly`（测试钩子 `FAIL_WRITE_AT`、`CANCEL_WRITE_AT`）。
- App 外壳 `src-tauri/`（包名 `kaola`，Tauri 2）：`main.rs` 提供界面调用的命令（`list_volumes` 只列 `/Volumes` 下带相机文件夹的盘；`scan_card`、`thumb`、`disk_info`、`pick_folder`、`duplicates`、`start_copy`、`start_reverify`、`cancel_task`、`reveal_path`、`open_license`，静帧用的 `stills_ready`、`stills_default_dir`、`still_preview`、`pick_lut`、`start_stills`），引擎事件走 `kaola` 频道（静帧事件类型以 `still` 开头，`tauri.js` 原样转给界面）。界面侧 `ui/tauri.js` 把按文件的事件换算成按片段的状态，接口和 `ui/demo.js` 一样。
- 打包：先 `tools/build_ffmpeg.sh`（只需一次：从 ffmpeg.org 下载 7.1.2 源码，编 LGPL、静态、只含解码的 ffmpeg + ffprobe 到 `vendor/ffmpeg/`，不进 git；App 把它们放进 `Contents/Resources/ffmpeg/`），再 `cd src-tauri && cargo tauri build --bundles app`，产物在 `target/release/bundle/macos/考拉考卡.app`。图标源图由 `tools/make_icon.py` 画出（和 `ui/img/logo.svg` 同一组数字，改 logo 要两边一起改），再 `cargo tauri icon src-tauri/icon-source.png`（只保留 Mac 用的尺寸）。
- 回放页 `ui/dev/replay.html`：在浏览器里用引擎录下的真实消息驱动界面（替代 App 的 Rust 部分），检查 `tauri.js` 和 `app.js`。先用 `kaola-cli --scan / <卡> <目标> --events / --check-dups / --reverify … --events` 把数据录到 `ui/dev/recordings/`（不进 git，打包前删掉），再打开 `http://localhost:8732/dev/replay.html`。
- 在 App 里测试：把样例卡做成 exFAT 磁盘映像挂载（`hdiutil create -fs ExFAT -volname A001TEST -srcfolder testdata/cards/A001TEST …`），App 会当成插入的卡。测完记得推出。
- 样例卡：`python3 -I testdata/make_sample_cards.py`，生成到 `testdata/cards/`（不进 git）。`A001TEST` 仿 FX5 卡结构，`A7_MIXED` 仿索尼微单照片 + 视频卡。内容是随机数据，不含任何真实素材。
- 界面：`ui/index.html` + `style.css` + `strings.js`（中文文字）+ `app.js`（界面逻辑）+ `stills.js`（静帧页面，标题栏「拷卡｜静帧」切换，`S.mode`；在 `app.js` 之前加载，只在函数里用 `app.js` 的东西）+ `demo.js`（演示后端，「演示控制」里有 X-OCN 与 XAVC 混合的 FX5 卡）。App 的内容安全策略不允许 HTML 里写 `style=""`，宽度等要用脚本设置（`el.style.width`）。在普通浏览器里打开时自动用演示后端，左下角有「演示控制」可切换场景；在 App 里时会用真后端（阶段三接入）。预览：`.claude/launch.json` 里的 `kaola-ui-demo`。
- 颜色、阴影都是 `ui/style.css` 开头的变量，浅色写在 `:root`，深色写在 `@media (prefers-color-scheme: dark)` 里，新加颜色两处都要写。字号、间距最初来自 insblocks（`insblocks/Apps/InsBlocksMac/Design/DesignSystem.swift`、`insblocks/docs/UI-design.md`）。数据之间用全角空白（U+2003）分隔，不用「·」。在浏览器里看深色：内置浏览器切到深色外观再刷新 `kaola-ui-demo`。

## 规则

- 测试真实存储卡时只用已备份的素材，绝不格式化卡。
