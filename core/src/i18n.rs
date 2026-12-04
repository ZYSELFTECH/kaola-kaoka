//! Engine and report texts: Simplified Chinese (default) and English.

pub fn tr(lang: &str, key: &str) -> &'static str {
    let l = usize::from(lang == "en");
    let row: [&'static str; 2] = match key {
        // errors before or during the copy
        "err_no_dest" => ["没有选择目标文件夹", "No destination selected"],
        "err_src" => ["找不到存储卡：{p}", "Card not found: {p}"],
        "err_dest" => ["找不到目标文件夹：{p}", "Destination not found: {p}"],
        "err_dest_in_src" => ["目标文件夹不能在存储卡里面：{p}", "The destination cannot be inside the card: {p}"],
        "err_space" => ["{p} 空间不足：剩余 {free}，需要 {need}", "Not enough space on {p}: {free} free, {need} needed"],
        "err_create" => ["无法创建 {p}：{e}", "Cannot create {p}: {e}"],
        "err_append" => ["找不到上次的拷贝文件夹：{p}", "Earlier copy folder not found: {p}"],
        "err_short" => ["文件比预期短（读到 {got} 字节，应为 {exp}）", "file shorter than expected ({got} bytes read, {exp} expected)"],
        "err_long" => ["文件比预期长（应为 {exp} 字节）", "file longer than expected ({exp} bytes expected)"],
        "err_size" => ["拷贝后的大小不对（{got} 字节，应为 {exp}）", "wrong size after copy ({got} bytes, {exp} expected)"],
        "err_src_changed" => ["拷贝过程中卡上的文件变了", "the file changed on the card during the copy"],
        "err_src_unstable" => [
            "两次读卡结果不同，读卡器或数据线可能有问题",
            "the card returned different data on the second read: check the reader and cable",
        ],
        "err_src_reread" => ["第二次读卡失败", "second card read failed"],
        "err_hash" => ["回读校验不一致", "read-back hash mismatch"],
        "err_missing" => ["文件不见了", "file missing"],
        "err_hash_changed" => ["内容和拷贝时不一致", "content differs from the copy"],
        "err_mhl_empty" => ["校验清单是空的：{p}", "The checksum list is empty: {p}"],
        "err_no_mhl" => ["这个文件夹里没有校验清单（.mhl）：{p}", "No checksum list (.mhl) in this folder: {p}"],
        "err_report" => ["无法写入报告 {p}：{e}", "Cannot write the report in {p}: {e}"],
        "cancelled_word" => ["已取消", "cancelled"],
        "reading" => ["读取", "reading"],
        "src_read" => ["读卡", "card read"],
        "write" => ["写入", "write"],
        "readback" => ["回读", "read-back"],
        "rename" => ["改名", "rename"],
        "sync" => ["写入硬盘", "disk flush"],
        // log messages
        "msg_summary" => ["{card}：{n} 个文件，{size}，拷到 {d} 个位置", "{card}: {n} files, {size}, to {d} destination(s)"],
        "msg_fail" => ["出错", "Error"],
        "msg_done" => ["完成：{n} 个文件，用时 {s} 秒（{r} MB/s）", "Done: {n} files in {s} s ({r} MB/s)"],
        "msg_done_errors" => ["结束，{n} 个文件出错", "Finished with {n} file(s) in error"],
        "msg_cancelled" => ["已取消，已完成的文件保留", "Cancelled; finished files are kept"],
        "msg_src_changed" => ["拷贝过程中卡上有 {n} 处变化", "{n} change(s) on the card during the copy"],
        "msg_cached_warn" => [
            "这个硬盘无法绕过系统缓存回读，校验可能读到的是内存里的数据",
            "This drive cannot be read back without the system cache; the check may have read memory",
        ],
        "msg_missing_clip" => ["卡的目录里有这条片段，但没有拷到：{p}", "Listed by the camera but not copied: {p}"],
        "msg_reverify" => ["补校验 {p}：{n} 个文件，{size}", "Re-verifying {p}: {n} files, {size}"],
        "msg_reverify_ok" => ["补校验通过：{n} 个文件和拷贝时一致", "Re-verification passed: {n} files match"],
        "msg_reverify_err" => ["补校验发现 {n} 个问题", "Re-verification found {n} problem(s)"],
        "msg_reverify_cancelled" => ["补校验已取消", "Re-verification cancelled"],
        "msg_extra" => ["校验清单里没有的文件（未校验）：{p}", "Not in the checksum list (not verified): {p}"],
        "msg_extra_more" => ["…还有 {n} 个", "… and {n} more"],
        "chg_unreadable" => ["拷完后无法重新读卡：{e}", "Cannot read the card again after copying: {e}"],
        "chg_added" => ["拷贝过程中卡上多了文件（没有拷）：{p}", "New file on the card during the copy (not copied): {p}"],
        "chg_modified" => ["拷完后卡上的文件被改了：{p}", "File changed on the card after it was copied: {p}"],
        "chg_removed" => ["拷完后卡上的文件不见了：{p}", "File removed from the card after it was copied: {p}"],
        // folder names in the copy
        "dir_video" => ["视频", "Video"],
        "dir_photo" => ["照片", "Photos"],
        "dir_audio" => ["音频", "Audio"],
        "dir_other" => ["其他", "Other"],
        "dir_aux" => ["_附属文件", "_Extras"],
        "report_suffix" => ["报告", "report"],
        "session_suffix" => ["第{n}次", "part{n}"],
        "reverify_suffix" => ["补校验", "reverify"],
        // report
        "report_title" => ["拷卡报告", "Card copy report"],
        "rv_title" => ["补校验报告", "Re-verification report"],
        "st_verified" => ["已完成", "Done"],
        "st_errors" => ["有错误", "Errors"],
        "st_cancelled" => ["已取消", "Cancelled"],
        "card" => ["存储卡", "Card"],
        "camera" => ["相机", "Camera"],
        "format" => ["格式", "Format"],
        "project" => ["项目", "Project"],
        "source" => ["来源", "Source"],
        "destination" => ["拷到", "Destination"],
        "folder" => ["文件夹", "Folder"],
        "start" => ["开始", "Start"],
        "end" => ["结束", "End"],
        "duration" => ["用时", "Duration"],
        "speed" => ["平均速度", "Average speed"],
        "verify" => ["校验", "Verification"],
        "level_fast" => ["快速（大小核对，卡未改动）", "Fast (sizes checked, card unchanged)"],
        "level_full" => ["严谨（每个文件从硬盘回读比对）", "Full (every file read back and compared)"],
        "reread_yes" => ["卡读了两遍", "card read twice"],
        "algorithm" => ["校验码", "Checksum"],
        "session" => ["本次", "This copy"],
        "session_n" => ["第 {n} 次拷入这个文件夹", "copy {n} into this folder"],
        "content" => ["内容", "Content"],
        "n_videos" => ["视频 {n} 条", "{n} videos"],
        "n_photos" => ["照片 {n} 张", "{n} photos"],
        "n_audios" => ["音频 {n} 条", "{n} recordings"],
        "n_other" => ["其他 {n} 个文件", "{n} other files"],
        "n_skipped" => ["跳过已拷过的 {n} 条", "{n} already copied, skipped"],
        "copied" => ["已拷贝", "Copied"],
        "col_name" => ["名称", "Name"],
        "col_dur" => ["时长", "Duration"],
        "col_size" => ["大小", "Size"],
        "col_status" => ["状态", "Status"],
        "col_path" => ["拷贝后的位置", "Path in the copy"],
        "col_hash" => ["校验码", "Checksum"],
        "ok" => ["完成", "OK"],
        "error" => ["出错", "Error"],
        "skipped" => ["已存在", "Already copied"],
        "videos" => ["视频", "Videos"],
        "photos" => ["照片", "Photos"],
        "audios" => ["音频", "Audio"],
        "others" => ["其他文件", "Other files"],
        "problems" => ["问题", "Problems"],
        "not_copied" => ["没有拷贝的相机系统文件", "Camera system files not copied"],
        "left_out" => ["没有拷贝的附属和其他文件", "Sidecar and other files not copied"],
        "left_out_note" => ["（设置里选了「只拷素材」）", "(“Footage only” chosen in settings)"],
        "not_copied_note" => ["（相机自己用的目录、缩略图和数据库）", "(the camera's own index, thumbnails and database)"],
        "rv_checked" => ["已校验", "Checked"],
        "rv_missing" => ["不见了", "missing"],
        "rv_damaged" => ["内容不一致", "content differs"],
        "rv_extra" => ["清单外的文件（未校验）", "Files not in the list (not verified)"],
        "based_on" => ["基于 Bandua（Domingo Olmo Martin，MIT 许可证）", "Based on Bandua by Domingo Olmo Martin (MIT)"],
        _ => ["?", "?"],
    };
    row[l]
}

/// Replaces `{key}` placeholders.
pub fn fill(s: &str, vars: &[(&str, String)]) -> String {
    let mut o = s.to_string();
    for (k, v) in vars {
        o = o.replace(&format!("{{{k}}}"), v);
    }
    o
}

pub fn date_fmt(_lang: &str) -> &'static str {
    "%Y-%m-%d %H:%M:%S"
}
