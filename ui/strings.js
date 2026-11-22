// 考拉考卡 interface strings. Simplified Chinese first; add another language as a sibling object.
"use strict";

const STRINGS = {
  zh: {
    app: "考拉考卡",
    source: "存储卡",
    dest: "拷到",
    pick_folder: "选择文件夹",
    pick_dest: "选择目标文件夹",
    change: "更改",
    no_card: "未发现存储卡",
    no_dest: "未选择",
    videos: "视频",
    photos: "照片",
    others: "其他",
    all: "全部",
    only_video: "仅视频",
    only_photo: "仅照片",
    clips: "片段",
    free: "剩余 {free}",
    need: "需要 {need}",
    short: "空间不足，还差 {gap}",
    folder: "文件夹",
    project_ph: "项目名",
    verify: "校验",
    fast: "快速",
    full: "严谨",
    start: "开始拷贝",
    cancel: "取消",
    copying: "拷贝中",
    verifying: "校验中",
    reverifying: "补校验中",
    preparing: "准备中",
    speed: "{v}/s",
    left: "剩余 {t}",
    count: "{n} / {total}",
    done_ok: "完成",
    done_err: "{n} 条出错",
    done_cancel: "已取消",
    reverify_ok: "补校验通过",
    reverify_err: "补校验发现 {n} 条有问题",
    copied_n: "拷贝 {n} 条",
    skipped_n: "跳过 {n} 条",
    elapsed: "用时 {t}",
    level_fast: "快速校验",
    level_full: "已回读校验",
    reveal: "在访达中显示",
    reverify: "补校验",
    next_card: "拷下一张",
    retry_failed: "重试出错的",
    st_copying: "拷贝中",
    st_verifying: "校验中",
    st_done: "完成",
    st_error: "出错",
    st_skipped: "已存在",
    // duplicate dialog
    dup_title: "这张卡拷过",
    dup_when: "上次",
    dup_where: "位置",
    dup_exist: "已存在",
    dup_new: "新增",
    dup_none_new: "没有新增",
    dup_skip: "跳过重复的",
    dup_all: "全部重新拷",
    n_items: "{n} 条",
    fatal_title: "没有完成",
    got_it: "知道了",
    // cancel dialog
    cancel_title: "取消拷贝？",
    cancel_kept: "已完成",
    keep_going: "继续拷贝",
    stop: "取消拷贝",
    // settings
    settings: "设置",
    set_dup: "遇到重复素材",
    set_dup_ask: "提醒我",
    set_dup_skip: "只拷新增",
    set_verify: "默认校验",
    set_split: "视频和照片",
    set_split_on: "分开放",
    set_split_off: "放一起",
    about: "关于",
    version: "版本 {v}",
    license: "开源许可证",
    close: "完成",
    units: ["B", "KB", "MB", "GB", "TB"],
    sec: "秒",
    months: "{m}月{d}日",
  },
};

let LANG = "zh";

function t(key, params) {
  const table = STRINGS[LANG] || STRINGS.zh;
  let s = table[key] ?? STRINGS.zh[key] ?? key;
  if (params && typeof s === "string") {
    for (const [k, v] of Object.entries(params)) s = s.split(`{${k}}`).join(String(v));
  }
  return s;
}
