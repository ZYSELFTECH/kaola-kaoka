<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="考拉考卡">
</p>

<h1 align="center">考拉考卡</h1>

<p align="center">轻量、上手简单的 Mac 拷卡软件，目标是兼容绝大部分相机的素材。拷完校验，出 MHL 清单和报告；顺手给 XAVC 等视频导出静帧。</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
    <img src="docs/images/screenshot-light.png" width="860" alt="考拉考卡界面">
  </picture>
</p>

## 下载

到 **[Releases 下载页](https://github.com/ZYSELFTECH/kaola-kaoka/releases)** 下载最新的 `kaola-kaoka-x.y.z-mac-arm64.zip`，解压后把「考拉考卡.app」拖进「应用程序」。

- 需要 Apple 芯片（M 系列）的 Mac，macOS 12 或更新。
- App 还没有苹果签名，第一次打开会被系统拦下：先双击一次，关掉提示，再到「系统设置 › 隐私与安全性」，在下方找到考拉考卡，点「仍要打开」。

## 拷卡

- **自动认卡**：插上卡就出现，显示每条片段的缩略图、时长、分辨率和帧率。认识索尼卡的目录（`*_CINE`、`XDROOT`、`M4ROOT`），X-OCN 和 XAVC 都行。
- **拷出来摊平**：所有片段放进同一个文件夹，不用一层层点进去；校验清单、报告等附属文件统一放 `_附属文件/`。
- **拷什么由你选**：默认只拷视频、照片、音频；也可以连同卡上其他文件一起拷，或者照卡原样整卡备份。
- **可以只拷一部分**：默认全选，可单选、Shift 连选、按格式整组选。
- **三档校验**
  - 快速（默认）：读一遍卡，边拷边算校验码，核对大小和数量。
  - 严谨：再把硬盘上的每个文件完整读回来核对。
  - 补校验：事后对已经拷好的文件夹补做严谨校验，不需要卡还插着。
- **重复素材**：拷过的片段会提醒，可选「跳过重复的」或「全部重新拷」。
- **文件夹命名**：可以在设置里改模板，比如 `{日期}_{项目}_{卡名}`。
- **报告**：每次拷完生成 MHL 校验清单和网页报告。

### 不会丢素材的做法

- 先写成临时文件，核对通过才改成正式名字；没通过的标成「.校验失败」，不会留下看着完整的半截文件。
- 拷之前和拷之后都检查卡上的文件有没有变。
- 已有的文件永远不覆盖，重名自动加 `_2`。
- 只读卡，不往卡上写任何东西，也不会格式化卡。

## 静帧

给 XAVC S / XAVC HS 这类 MP4 素材每条导出一张静帧，不用打开剪辑软件。

- 按设定的秒数取帧，超过片长就取最后一帧。
- 导出 JPG 或 16 位 TIFF。
- 颜色可以保留 Log 原样，或者套自己添加的 LUT（.cube）。
- 默认存进这张卡的拷贝文件夹里的 `静帧/`，也可以在设置里改成固定位置。
- X-OCN（RAW）暂不支持导出静帧。

## 反馈问题

遇到问题或有想要的功能，请到 **[Issues](https://github.com/ZYSELFTECH/kaola-kaoka/issues)** 提。报问题时写上考拉考卡版本、相机和卡的型号、拷到哪里（本机硬盘 / 移动硬盘 / NAS），以及出错时的截图。

## 已知限制

- 目前只有 Mac 版。
- 目前用真机实测过的只有 Sony FX5 和 Sony A7S III，其他相机的卡可能认不全；拿不准时可以在设置里选「整卡备份」，保证一个文件都不漏。更多设备的支持见 [#1](https://github.com/ZYSELFTECH/kaola-kaoka/issues/1)。
- 校验清单是 MHL 1.1，还不是 ASC MHL v2。

## 从源码构建

需要 Rust（[rustup.rs](https://rustup.rs)）和 Tauri 命令行工具（`cargo install tauri-cli --version "^2"`）。

```bash
cargo test -p kaola-core        # 引擎测试
tools/build_ffmpeg.sh           # 只需一次：编译打包用的精简版 ffmpeg
cd src-tauri && cargo tauri build --bundles app
```

产物在 `target/release/bundle/macos/考拉考卡.app`。代码结构和开发约定见 [CLAUDE.md](CLAUDE.md)。

## 致谢与许可

- 考拉考卡基于 Domingo Olmo Martin 的开源拷卡软件 [Bandua](https://github.com/tetsujin28/bandua)（MIT 许可）改写，拷贝与校验的核心做法来自 Bandua。
- 静帧功能使用 [FFmpeg](https://ffmpeg.org) 7.1.2，按 LGPL v2.1 编译（不含 GPL 和非自由组件），源码见 <https://ffmpeg.org/releases/ffmpeg-7.1.2.tar.xz>，编译脚本是 `tools/build_ffmpeg.sh`。
- 考拉考卡本身使用 [MIT 许可](LICENSE)。
