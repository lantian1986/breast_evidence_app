use super::*;
use intake::ai;
use library::intake::{self, Item, Plan};
use std::path::PathBuf;
pub struct Center {
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub settings: bool,
    offline: bool,
    pending: Vec<PathBuf>,
    endpoint: Entity<TextInput>,
    model: Entity<TextInput>,
    auth: bool,
    key: Entity<TextInput>,
    saved_endpoint: String,
    sealed: Vec<u8>,
    pages: Vec<String>,
    draft: Option<Item>,
    message: String,
    pub open: bool,
    input: Entity<TextInput>,
    pub guide: bool,
    busy: bool,
    items: Vec<Item>,
    status: String,
    pub detail: Option<usize>,
}
impl Center {
    pub fn new(cx: &mut Context<Desk>) -> Self {
        let cfg = ai::Config::load(&backup::root());
        let key = field("", "粘贴 API Key，留空可使用已保存的密钥", cx);
        key.update(cx, |t, _| t.secret = true);
        let endpoint = field(
            &cfg.endpoint,
            "完整地址，例如 http://127.0.0.1:11434/v1/chat/completions",
            cx,
        );
        let mut last = cfg.endpoint.clone();
        cx.observe(&endpoint, move |s, e, cx| {
            let url = e.read(cx).content.trim().to_string();
            if url != last {
                last = url;
                s.center.key.update(cx, |t, cx| {
                    t.reset();
                    cx.notify()
                });
                s.center.message.clear();
                cx.notify()
            }
        })
        .detach();
        Self {
            cancel: None,
            settings: false,
            offline: false,
            pending: vec![],
            endpoint,
            key,
            saved_endpoint: cfg.endpoint,
            sealed: cfg.sealed,
            model: field(&cfg.model, "服务端提供的模型名称", cx),
            auth: cfg.auth,
            pages: vec![],
            draft: None,
            message: String::new(),
            open: std::env::args_os().any(|a| a == "--import"),
            input: field("", "粘贴 PMID、DOI 或 PubMed 链接，多个用空格分隔", cx),
            guide: false,
            busy: false,
            items: vec![],
            status: String::new(),
            detail: None,
        }
    }
}
impl Center {
    fn config(&self, cx: &App) -> ai::Config {
        ai::Config {
            endpoint: self.endpoint.read(cx).content.trim().into(),
            model: self.model.read(cx).content.trim().into(),
            auth: self.auth,
            key: self.key.read(cx).content.trim().into(),
            sealed: if self.endpoint.read(cx).content.trim() == self.saved_endpoint {
                self.sealed.clone()
            } else {
                vec![]
            },
        }
    }
    fn clear_detail(&mut self) {
        self.detail = None;
        self.pages.clear();
        self.draft = None;
        self.message.clear();
        self.settings = false;
    }
}
enum TaskKind {
    Test,
    Parse,
    Extract,
}
impl Desk {
    pub fn receive_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.center.open
            && self.center.busy
            && self.center.detail.is_none()
            && !self.center.settings
        {
            self.center.pending.extend(paths);
            cx.notify();
            return;
        }
        if self.edit.is_some()
            || self.book.is_some()
            || self.reader.is_some()
            || self.panel.open
            || self.comparing
            || self.center.settings
            || self.center.busy
            || self.center.draft.is_some()
        {
            rfd::MessageDialog::new()
                .set_title("暂未导入")
                .set_description("请先完成当前操作，回到资料库或导入列表后重新拖入。")
                .show();
            return;
        }
        if !self.center.open {
            self.center.guide = self.scope == 3
        }
        self.center.open = true;
        self.center.clear_detail();
        self.batch(0, paths, cx)
    }
    fn ai_job(&mut self, task: TaskKind, cx: &mut Context<Self>) {
        let hub = &mut self.center;
        if hub.busy {
            return;
        }
        let cfg = hub.config(cx);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if matches!(task, TaskKind::Extract) {
            hub.cancel = Some(cancel.clone())
        }
        let item = hub.detail.map(|i| hub.items[i].clone());
        let mut pages = std::mem::take(&mut hub.pages);
        hub.busy = true;
        hub.status = match task {
            TaskKind::Test => "正在测试模型连接…",
            TaskKind::Parse => "正在本地逐页解析 PDF…",
            TaskKind::Extract => "正在分段提取，请等待全部片段通过校验…",
        }
        .into();
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let mut draft = None;
            let result = (|| -> Fallible<String> {
                match task {
                    TaskKind::Test => cfg.test(),
                    TaskKind::Parse => {
                        pages = ai::pages(item.as_ref().unwrap())?;
                        let empty = pages.iter().filter(|s| s.is_empty()).count();
                        Ok(format!(
                            "共 {} 页，{} 页未提取到文字。扫描页请先 OCR，表格和分栏请核对原件。",
                            pages.len(),
                            empty
                        ))
                    }
                    TaskKind::Extract => {
                        draft = Some(ai::extract(item.as_ref().unwrap(), &pages, &cfg, &cancel)?);
                        Ok("请逐条核对下方字段与页码，采纳后仍需勾选并确认导入。".into())
                    }
                }
            })()
            .unwrap_or_else(|e| format!("操作失败：{e}"));
            (pages, draft, result)
        });
        cx.spawn(async move |this, cx| {
            let (pages, draft, message) = job.await;
            let _ = this.update(cx, |s, cx| {
                let h = &mut s.center;
                h.cancel = None;
                h.pages = pages;
                if draft.is_some() {
                    h.draft = draft
                }
                h.message = message;
                h.status.clear();
                h.busy = false;
                cx.notify()
            });
        })
        .detach()
    }
    pub fn batch(&mut self, mode: u8, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.center.busy {
            return;
        }
        if mode == 2 && self.db.is_none() {
            self.center.status = "当前库无法打开，请先恢复数据库".into();
            cx.notify();
            return;
        }
        let hub = &mut self.center;
        let text = if mode == 0 && paths.is_empty() {
            let t = hub.input.read(cx).content.to_string();
            hub.input.update(cx, |t, cx| {
                t.reset();
                cx.notify()
            });
            t
        } else {
            String::new()
        };
        let guide = hub.guide;
        let auto = mode == 0 && !paths.is_empty() && !hub.offline;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if auto {
            hub.cancel = Some(stop.clone())
        }
        let (progress, updates) = async_channel::unbounded::<String>();
        cx.spawn(async move |this, cx| {
            while let Ok(message) = updates.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if s.center.busy
                            && s.center
                                .cancel
                                .as_ref()
                                .is_some_and(|v| !v.load(std::sync::atomic::Ordering::Relaxed))
                        {
                            s.center.status = message;
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut items = hub.items.clone();
        let plans = intake::preview(&items, &self.cards, &self.docs);
        hub.busy = true;
        hub.status = match mode {
            1 => "正在查询 Europe PMC / Crossref，仅发送标识符…",
            2 => "正在逐项保存，请勿关闭窗口…",
            _ => "正在本地识别文件和编号…",
        }
        .into();
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let status = match mode {
                1 => {
                    let mut n = 0;
                    for (i, action) in items.iter_mut().zip(plans) {
                        if !matches!(action, Plan::Skip(_))
                            && i.selected
                            && !i.ids().is_empty()
                            && i.error.is_empty()
                        {
                            i.enrich();
                            n += 1;
                            std::thread::sleep(std::time::Duration::from_millis(180))
                        }
                    }
                    format!("已查询 {n} 条，请核对题名和编号。")
                }
                2 => {
                    let mut saved = 0;
                    let mut failed = 0;
                    match Store::open(&backup::root().join("data")) {
                        Ok(mut db) => {
                            for (item, action) in items.iter_mut().zip(plans) {
                                if item.selected && !matches!(action, Plan::Skip(_)) {
                                    match db.commit_item(item) {
                                        Ok(_) => {
                                            item.selected = false;
                                            item.error = "已保存".into();
                                            saved += 1
                                        }
                                        Err(e) => {
                                            item.selected = false;
                                            item.error = format!("保存失败：{e}");
                                            failed += 1
                                        }
                                    }
                                }
                            }
                            format!(
                                "已保存 {saved} 条，失败 {failed} 条，其余未写入。返回研究库查看。"
                            )
                        }
                        Err(e) => format!("无法写入：{e}"),
                    }
                }
                _ => {
                    let mut list = intake::scan(paths, text, guide);
                    let n = list.len();
                    if auto {
                        let mut cache = std::collections::HashMap::new();
                        for (idx, i) in list.iter_mut().enumerate() {
                            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            if !i.raw
                                || i.pdf.is_none()
                                || !i.selected
                                || !i.error.is_empty()
                                || i.ids().is_empty()
                            {
                                continue;
                            }
                            let _ = progress.try_send(format!(
                                "正在补全题录 {}/{} · {} · {}",
                                idx + 1,
                                n,
                                i.card.fields[0],
                                i.card.fields[17]
                            ));
                            let key = i.ids();
                            if let Some(m) = cache.get(&key) {
                                i.apply_metadata(m)
                            } else {
                                let m = key.iter().find_map(|id| crate::ids::lookup(id));
                                i.apply_metadata(&m);
                                cache.insert(key, m);
                                std::thread::sleep(std::time::Duration::from_millis(180))
                            }
                        }
                    }
                    items.extend(list);
                    format!("新增 {n} 条预览。确认前不会写入资料库。")
                }
            };
            (items, status)
        });
        cx.spawn(async move |this, cx| {
            let (items, status) = job.await;
            let _ = this.update(cx, |s, cx| {
                s.center.cancel = None;
                s.center.items = items;
                s.center.status = status;
                s.center.busy = false;
                if !s.center.pending.is_empty() {
                    let paths = std::mem::take(&mut s.center.pending);
                    s.batch(0, paths, cx)
                }
                if mode == 2 {
                    s.reload()
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub fn import_view(&self, palette: [Rgba; 7], cx: &mut Context<Self>) -> Div {
        let [paper, side, ink, muted, accent, tint, line] = palette;
        let hub = &self.center;
        let b = |idx: usize, label: &str, on: bool| {
            row()
                .id(("intake", idx))
                .h(px(34.))
                .px_3()
                .rounded_md()
                .cursor_pointer()
                .bg(if on { tint } else { paper })
                .text_color(if on { accent } else { ink })
                .hover(move |s| s.bg(tint))
                .child(label.to_string())
        };
        let mut ui =
            column()
                .size_full()
                .p_5()
                .gap_3()
                .text_sm()
                .font_family("Microsoft YaHei")
                .bg(side)
                .text_color(ink)
                .child(
                    row()
                        .justify_between()
                        .child(div().text_xl().font_weight(FontWeight::BOLD).child(
                            if hub.settings {
                                "设置"
                            } else {
                                "智能导入中心"
                            },
                        ))
                        .when(!hub.busy && !hub.settings, |r| {
                            r.child(b(0, "‹ 返回资料库", false).on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.center.open = false;
                                    s.center.clear_detail();
                                    cx.notify()
                                },
                            )))
                        }),
                );
        if hub.busy {
            return ui
                .child(hub.status.clone())
                .when(!hub.pending.is_empty(), |d| {
                    d.child(format!("另有 {} 个文件等待导入", hub.pending.len()))
                })
                .when(hub.cancel.is_some(), |d| {
                    d.child(
                        row().child(b(29, "停止后续请求", false).on_click(cx.listener(
                            |s, _, _, cx| {
                                if let Some(flag) = &s.center.cancel {
                                    flag.store(true, std::sync::atomic::Ordering::Relaxed)
                                }
                                s.center.status =
                                    "正在等待当前请求结束，本批后续请求将停止。".into();
                                cx.notify()
                            },
                        ))),
                    )
                });
        }
        if hub.settings {
            let back = b(21, "‹ 返回资料库", false).on_click(cx.listener(|s, _, _, cx| {
                s.center.settings = false;
                s.center.open = false;
                s.center.message.clear();
                cx.notify()
            }));
            let clear = b(30, "清除密钥", false).on_click(cx.listener(|s, _, _, cx| {
                let h = &mut s.center;
                h.key.update(cx, |t, cx| {
                    t.reset();
                    cx.notify()
                });
                h.sealed.clear();
                h.auth = false;
                h.message = "已清空，请保存配置以删除本机密钥。".into();
                cx.notify()
            }));
            let fallback = b(
                22,
                if hub.auth {
                    "✓ 备用 BE_AI_KEY"
                } else {
                    "□ 备用 BE_AI_KEY"
                },
                hub.auth,
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.center.auth = !s.center.auth;
                cx.notify()
            }));
            let save = b(23, "保存配置", true).on_click(cx.listener(|s, _, _, cx| {
                let cfg = s.center.config(cx);
                let h = &mut s.center;
                h.message = match cfg.save(&backup::root()) {
                    Ok(()) => {
                        let saved = ai::Config::load(&backup::root());
                        h.saved_endpoint = saved.endpoint;
                        h.sealed = saved.sealed;
                        h.auth = saved.auth;
                        h.key.update(cx, |t, cx| {
                            t.reset();
                            cx.notify()
                        });
                        "模型配置已保存".into()
                    }
                    Err(e) => e.to_string(),
                };
                cx.notify()
            }));
            let test = b(24, "测试连接", false)
                .on_click(cx.listener(|s, _, _, cx| s.ai_job(TaskKind::Test, cx)));
            let key_label = if !hub.sealed.is_empty()
                && hub.endpoint.read(cx).content.trim() == hub.saved_endpoint
            {
                "API Key · 本接口已保存，输入新密钥可替换"
            } else {
                "API Key · 本地免密服务可留空"
            };
            let form = column()
                .flex_shrink_0()
                .gap_2()
                .bg(paper)
                .p_4()
                .rounded_lg()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("AI 模型配置"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("兼容 Chat Completions 接口。文献题录识别无需配置 AI。"),
                )
                .child("完整接口地址（不含密钥）")
                .child(hub.endpoint.clone())
                .child("模型名称")
                .child(hub.model.clone())
                .child(key_label)
                .child(hub.key.clone())
                .child(row().gap_2().child(clear).child(fallback))
                .child(div().text_xs().text_color(muted).child(
                    "密钥由 Windows 当前账户加密保存。更改地址会清空输入。仅向可信地址测试连接。",
                ));
            return ui
                .child(row().child(back))
                .child(
                    column()
                        .id("settings-form")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(form),
                )
                .child(
                    row()
                        .gap_2()
                        .child(test)
                        .child(save)
                        .child(div().flex_1().child(hub.message.clone())),
                );
        }
        if let Some(n) = hub.detail {
            let original = &hub.items[n];
            let i = hub.draft.as_ref().unwrap_or(original);
            let cfg = hub.config(cx);
            let labels = if i.card.guide { GUIDE } else { ROWS };
            return ui
                .child(
                   row().gap_2().child(b(1,"‹ 返回预览",true).on_click(cx.listener(|s,_,_,cx|{s.center.clear_detail();cx.notify()})))
                   .when(original.pdf.is_some(),|r|r
                   .when(hub.pages.is_empty(),|r|r.child(b(25,"本地解析全文",true).on_click(cx.listener(|s,_,_,cx|s.ai_job(TaskKind::Parse,cx)))))
                   .when(original.raw && original.error.is_empty() && hub.pages.iter().any(|p|!p.is_empty()) && hub.draft.is_none() && cfg.validate().is_ok(),|r|r.child(b(26,if i.card.guide{"确认发送全文并提取指南"}else{"确认发送全文并提取研究"},true).on_click(cx.listener(|s,_,_,cx|s.ai_job(TaskKind::Extract,cx)))))
                   .when(hub.draft.is_some(),|r|r.child(b(27,"采纳为待选草稿",true).on_click(cx.listener(move|s,_,_,cx|{
                   let h=&mut s.center;h.items[n]=h.draft.take().unwrap();h.clear_detail();h.status="已采纳，请勾选草稿后确认导入。".into();cx.notify()
                   }))).child(b(28,"放弃提取",false).on_click(cx.listener(|s,_,_,cx|{s.center.draft=None;s.center.message.clear();cx.notify()})))))
                )
                .when(!hub.pages.is_empty() && original.raw && hub.draft.is_none(),|d|d.child(div().text_xs().text_color(accent).child(if cfg.validate().is_err(){"仅本地预览。请返回主页，打开左下角「设置」配置 AI。".into()}else{format!("{} 页缺少文字 · 发送目标 {} · {} · {}。请确认全文发送授权，分段请求可能产生费用。",hub.pages.iter().filter(|p|p.is_empty()).count(),cfg.endpoint,cfg.model,if !cfg.key.is_empty()|| !cfg.sealed.is_empty(){"使用 API Key"}else if cfg.auth{"携带 BE_AI_KEY"}else{"无密钥"})})))
                .when(!hub.message.is_empty(),|d|d.child(hub.message.clone()))                .child(
                    column()
                        .id("inspection")
                        .flex_1()
                        .overflow_y_scroll()
                        .bg(paper)
                        .p_4()
                        .gap_3()
                        .child(i.origin.clone())
                        .when(i.note!=i.card.fields[16],|d|d.child(i.note.clone()))
                        .children(i.card.chapters.iter().map(|ch| {
                            column()
                                .gap_1()
                                .flex_shrink_0()
                                .child(ch.title.clone())
                                .children(ch.recommendations.iter().map(|r| {
                                    div().child(format!(
                                        "{} · {} · {} · {} · {} · {} · {} · {}",
                                        r.scenario, r.text, r.strength, r.grade,r.limits,r.studies,r.location,r.page.map(|p|format!("PDF 第 {p} 页")).unwrap_or_default()
                                    ))
                                }))
                        }))
                        .child(i.error.clone())
                        .children(
                            labels
                                .into_iter()
                                .flatten()
                                .enumerate()
                                .filter(|(k, _)| !i.card.fields[*k].is_empty())
                                .map(|(k, label)| {
                                    column()
                                        .flex_shrink_0()
                                        .gap_1()
                                        .child(div().text_color(muted).child(format!("{} {}",label,i.links.iter().filter(|(field,_)|*field==k).map(|(_,p)|format!("P{p}")).collect::<Vec<_>>().join(" "))))
                                        .child(i.card.fields[k].clone())
                                }),
                        )
                        .children(hub.pages.iter().enumerate().map(|(idx,t)|column().flex_shrink_0().gap_1().child(div().text_color(accent).child(format!("PDF 第 {} 页",idx+1))).child(if t.is_empty(){"未识别文字".to_owned()}else{t.clone()}))).when_some(i.pdf.as_ref(), |d, (path, _, pages)| {
                            d.child(format!(
                                "{} · {} 页 · {} 条页码关联",
                                path.display(),
                                pages,
                                i.links.len()
                            ))
                        }),
                );
        }
        let plans = intake::preview(&hub.items, &self.cards, &self.docs);
        let count = plans
            .iter()
            .zip(&hub.items)
            .filter(|(a, i)| i.selected && !matches!(a, Plan::Skip(_)))
            .count();
        ui = ui
            .child(
                row()
                    .gap_2()
                    .children(
                        ["临床研究", "临床指南"]
                            .into_iter()
                            .enumerate()
                            .map(|(j, label)| {
                                b(2 + j, label, hub.guide == (j == 1)).on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        s.center.guide = j == 1;
                                        cx.notify()
                                    },
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .text_xs()
                            .child("点击题名查看详情及全文。"),
                    )
                    .child(
                        b(
                            31,
                            if hub.offline {
                                "仅本地识别"
                            } else {
                                "✓ 自动联网补全题录"
                            },
                            !hub.offline,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.center.offline = !s.center.offline;
                            cx.notify()
                        })),
                    ),
            )
            .child(
                row()
                    .id("drop-target")
                    .bg(paper)
                    .rounded_lg()
                    .p_4()
                    .border_1()
                    .border_color(line)
                    .gap_2()
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(tint))
                    .on_drop(
                        cx.listener(|s, p: &ExternalPaths, _, cx| {
                            s.batch(0, p.paths().to_vec(), cx)
                        }),
                    )
                    .child(
                        column()
                            .flex_1()
                            .child("拖入 PDF、JSON 证据包或文件夹")
                            .child(
                                div()
                                    .text_color(muted)
                                    .text_xs()
                                    .child("可多选 · 自动查询仅发送 DOI / PMID，不上传 PDF"),
                            ),
                    )
                    .child(b(4, "选择文件", true).on_click(cx.listener(|s, _, _, cx| {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("PDF / JSON", &["pdf", "json"])
                            .pick_files()
                        {
                            s.batch(0, p, cx)
                        }
                    })))
                    .child(
                        b(5, "选择文件夹", true).on_click(cx.listener(|s, _, _, cx| {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                s.batch(0, vec![p], cx)
                            }
                        })),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(hub.input.clone()))
                    .child(
                        b(6, "识别编号", true)
                            .on_click(cx.listener(|s, _, _, cx| s.batch(0, vec![], cx))),
                    )
                    .child(
                        b(7, "手动补全题录", false)
                            .on_click(cx.listener(|s, _, _, cx| s.batch(1, vec![], cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(if hub.status.is_empty() {
                        "自动补全使用 Europe PMC 或 Crossref。请核对识别结果，新增卡片均为草稿。"
                            .into()
                    } else {
                        hub.status.clone()
                    }),
            );
        let list = column()
            .id("preview")
            .bg(paper)
            .rounded_md()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when(hub.items.is_empty(), |d| {
                d.child(
                    div()
                        .p_5()
                        .text_color(muted)
                        .child("等待添加资料 · 预览中可点击题名查看字段及附件"),
                )
            })
            .children(hub.items.iter().zip(plans).enumerate().map(|(n, (i, a))| {
                let (eligible, status) = match a {
                    Plan::New => (
                        true,
                        if i.card.guide {
                            "新增指南".into()
                        } else {
                            "新增研究".into()
                        },
                    ),
                    Plan::Attach(_, title) => (true, format!("仅附加 PDF 至 {title}")),
                    Plan::Skip(e) => (false, e),
                };
                row()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(line)
                    .flex_shrink_0()
                    .child(
                        b(
                            100 + n,
                            if !eligible {
                                "—"
                            } else if i.selected {
                                "✓"
                            } else {
                                "□"
                            },
                            eligible && i.selected,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if eligible {
                                s.center.items[n].selected = !s.center.items[n].selected;
                                cx.notify()
                            }
                        })),
                    )
                    .child(
                        column()
                            .id(("inspect", n))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .hover(move |s| s.text_color(accent))
                            .child(div().truncate().child(if i.card.fields[0].is_empty() {
                                i.origin.clone()
                            } else {
                                i.card.fields[0].clone()
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .truncate()
                                    .child(format!("{}  {}", i.card.fields[17], i.note)),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.center.detail = Some(n);
                                cx.notify()
                            })),
                    )
                    .child(
                        div()
                            .w(px(235.))
                            .text_xs()
                            .text_color(if eligible { accent } else { muted })
                            .child(status),
                    )
            }));
        ui.child(list).child(
            row()
                .justify_between()
                .child(format!("预览 {} 条 · 待写入 {count} 条", hub.items.len()))
                .child(
                    row()
                        .gap_2()
                        .children(["全选", "全不选", "清空预览"].into_iter().enumerate().map(
                            |(j, label)| {
                                b(8 + j, label, false).on_click(cx.listener(move |s, _, _, cx| {
                                    if j == 2 {
                                        s.center.items.clear();
                                        s.center.status.clear()
                                    } else {
                                        for i in &mut s.center.items {
                                            i.selected = j == 0 && i.error.is_empty()
                                        }
                                    }
                                    cx.notify()
                                }))
                            },
                        ))
                        .when(count > 0, |r| {
                            r.child(
                                b(11, "确认导入", true)
                                    .on_click(cx.listener(|s, _, _, cx| s.batch(2, vec![], cx))),
                            )
                        }),
                ),
        )
    }
}
