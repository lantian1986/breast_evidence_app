#![windows_subsystem = "windows"]
mod backup;
mod book;
mod center;
mod compare;
mod drop_files;
mod ids;
mod input;
mod panel;
mod reader;
const GUIDE: [[&str; 4]; 5] = [
    ["指南名称", "标签（逗号分隔）", "发布机构", "年份 / 版本"],
    ["适用人群", "疾病阶段", "临床问题", "适用范围"],
    ["推荐意见", "推荐强度", "证据等级", "例外与限制"],
    ["更新日期", "主要变化", "既往版本", "审核备注"],
    ["来源与链接", "DOI / ISBN", "附件说明", "章节与图表"],
];
const GTABS: [&str; 5] = ["概览", "适用范围", "推荐", "更新", "原文"];
mod library;
use gpui::{prelude::*, *};
use library::*;

const TABS: [&str; 5] = ["概览", "研究设计", "基线", "结果", "原文"];
const ROWS: [[&str; 4]; 5] = [
    [
        "研究简称",
        "标签（逗号分隔）",
        "登记号 / NCT",
        "研究全称或备注",
    ],
    ["研究类型", "入排标准", "治疗分组", "主要终点"],
    ["分析人群", "样本量", "年龄与基线", "分期与淋巴结特征"],
    ["分析批次", "随访时间", "效应量及区间", "原文出处"],
    ["发表记录", "DOI / PMID", "附件说明", "页码与图表"],
];
use input::{TextInput, field};
struct Desk {
    book: Option<book::Book>,
    center: center::Center,
    panel: panel::Panel,
    topics_open: bool,
    comparing: bool,
    mask: u8,
    section: usize,
    copied: bool,
    docs: Vec<Document>,
    reader: Option<reader::Reader>,
    generation: usize,
    db: Option<Store>,
    cards: Vec<Card>,
    selected: String,
    scope: usize,
    tab: usize,
    dark: bool,
    search: Entity<TextInput>,
    tag: String,
    edit: Option<(Card, Vec<Entity<TextInput>>)>,
    error: String,
}
impl Desk {
    fn new(cx: &mut Context<Self>) -> Self {
        let search = field("", "名称、机构、关键词", cx);
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let open = || -> Result<Store, Box<dyn std::error::Error>> {
            let dir = std::env::current_exe()?.parent().unwrap().join("data");
            std::fs::create_dir_all(&dir)?;
            if dir.join("evidence.db").exists() != dir.join("personal.db").exists() {
                return Err("数据文件不完整，请从备份与迁移恢复".into());
            }
            Ok(Store::open(&dir)?)
        };
        let (db, error) = match open() {
            Ok(db) => (Some(db), String::new()),
            Err(e) => (None, format!("数据库无法打开：{e}")),
        };
        let mut app = Self {
            book: None,
            center: center::Center::new(cx),
            panel: panel::Panel {
                open: std::env::args_os().any(|a| a == "--backup"),
                ..Default::default()
            },
            topics_open: false,
            comparing: std::env::args_os().any(|a| a == "--compare"),
            mask: 63,
            section: 0,
            copied: false,
            docs: vec![],
            reader: None,
            generation: 0,
            db,
            error,
            cards: vec![],
            selected: String::new(),
            scope: if std::env::args_os().any(|a| a == "--guides" || a == "--guide-book") {
                3
            } else {
                0
            },
            tab: 0,
            dark: false,
            search,
            tag: String::new(),
            edit: None,
        };
        app.reload();
        if std::env::args_os().any(|a| a == "--guide-book") {
            app.book = app
                .cards
                .iter()
                .find(|x| x.guide && !x.deleted)
                .cloned()
                .map(book::Book::new);
        }
        app
    }
    fn reload(&mut self) {
        if let Some(db) = &self.db {
            match db.all() {
                Ok(v) => {
                    self.cards = v;
                    match db.documents() {
                        Ok(list) => self.docs = list,
                        Err(e) => {
                            self.error = e.to_string();
                            return;
                        }
                    }
                    self.error.clear()
                }
                Err(e) => self.error = e.to_string(),
            }
        }
    }
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.topics_open = false;
        self.search.update(cx, |t, cx| {
            t.reset();
            cx.notify()
        });
        self.tag.clear();
        if self.scope != 3 {
            self.scope = 0;
        }
        self.tab = 0;
    }
    fn begin(&mut self, c: Card, cx: &mut Context<Self>) {
        let fields = c.fields.iter().map(|v| field(v, "尚未录入", cx)).collect();
        self.edit = Some((c, fields));
        self.error.clear();
        self.tab = 0;
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let (base, inputs) = self.edit.as_ref().unwrap();
        let mut c = base.clone();
        for (v, input) in c.fields.iter_mut().zip(inputs) {
            *v = input.read(cx).content.trim().to_string();
        }
        if c.fields[0].is_empty() {
            self.tab = 0;
            self.error = "请填写名称".into();
            cx.notify();
            return;
        }
        if c.guide
            && self.cards.iter().any(|v| {
                v.guide
                    && v.id != c.id
                    && v.fields[3].eq_ignore_ascii_case(&c.fields[3])
                    && ((!c.series.is_empty() && c.series == v.series)
                        || (v.fields[0].eq_ignore_ascii_case(&c.fields[0])
                            && v.fields[2].eq_ignore_ascii_case(&c.fields[2])))
            })
        {
            self.error = "同机构、同名称及版本的指南已存在，请检查回收站或修改版本号".into();
            self.tab = 0;
            cx.notify();
            return;
        }
        if !c.guide
            && !c.fields[2].is_empty()
            && self
                .cards
                .iter()
                .any(|x| !x.guide && x.id != c.id && x.fields[2].eq_ignore_ascii_case(&c.fields[2]))
        {
            self.tab = 0;
            self.error = "登记号已存在，请检查研究库及回收站".into();
            cx.notify();
            return;
        }
        match self.db.as_mut().unwrap().save(&c) {
            Ok(id) => {
                self.selected = id;
                self.edit = None;
                self.reset(cx);
                self.scope = if c.guide { 3 } else { 0 };
                self.reload()
            }
            Err(e) => self.error = format!("未保存，请检查版本或写入权限：{e}"),
        }
        cx.notify()
    }
}

fn column() -> Div {
    div().flex().flex_col()
}
fn row() -> Div {
    div().flex().items_center()
}
fn main() {
    let base = backup::root();
    let _lock = match backup::lock(&base).and_then(|f| {
        backup::recover(&base)?;
        Ok(f)
    }) {
        Ok(f) => f,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_title("Breast Evidence")
                .set_description(format!("请使用可写目录，并检查是否重复启动。{e}"))
                .show();
            return;
        }
    };
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--backup-to")) {
        let Some(folder) = args.next() else {
            std::process::exit(2)
        };
        if backup::export(&base, std::path::Path::new(&folder)).is_err() {
            std::process::exit(1)
        }
        return;
    }
    Application::new().run(|cx| {
        input::bind(cx);
        let bounds = Bounds::centered(None, size(px(1060.), px(650.)), cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Breast Evidence   /   0.1.10".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.), px(545.))),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let mut app = Desk::new(cx);
                    if let Some(rx) = drop_files::install(window) {
                        cx.spawn(async move |this, cx| {
                            while let Ok(paths) = rx.recv().await {
                                if this.update(cx, |s, cx| s.receive_files(paths, cx)).is_err() {
                                    break;
                                }
                            }
                        })
                        .detach();
                    } else {
                        app.error
                            .push_str(" 无法启用 Windows 拖放，请使用选择文件。")
                    }
                    let paths: Vec<_> = std::env::args_os()
                        .skip(1)
                        .map(std::path::PathBuf::from)
                        .filter(|p| p.is_file() || p.is_dir())
                        .collect();
                    if !paths.is_empty() {
                        app.receive_files(paths, cx)
                    }
                    app
                })
            },
        )
        .unwrap();
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        cx.activate(true);
    });
}
impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.reader.is_some() {
            return self.reader_view(cx);
        }
        let [paper, side, ink, muted, accent, tint, line] = palette(self.dark);
        if self.book.is_some() {
            return self.book_view([paper, side, ink, muted, accent, tint, line], cx);
        }
        if self.center.open {
            return self.import_view([paper, side, ink, muted, accent, tint, line], cx);
        }
        if self.panel.open {
            return self.panel_view([paper, side, ink, muted, accent, tint, line], cx);
        }
        if self.comparing {
            return self.compare_view([paper, side, ink, muted, accent, tint, line], cx);
        }
        let button = |id: usize, active: bool| {
            row()
                .id(("action", id))
                .cursor_pointer()
                .rounded_md()
                .px_3()
                .h(px(36.))
                .text_color(if active { accent } else { ink })
                .when(active, |d| d.bg(tint).font_weight(FontWeight::SEMIBOLD))
                .hover(move |s| s.bg(tint))
        };
        let editing = self.edit.is_some();
        let q = self.search.read(cx).content.clone();
        let visible: Vec<_> = self
            .cards
            .iter()
            .filter(|c| c.matches(self.scope, &q, &self.tag))
            .collect();
        if !editing {
            reconcile(&visible, &mut self.selected, &mut self.tab);
        }
        let tags: std::collections::BTreeSet<_> = self
            .cards
            .iter()
            .filter(|c| !c.deleted)
            .flat_map(Card::tags)
            .collect();
        let nav = column()
            .bg(side)
            .w(px(180.))
            .flex_shrink_0()
            .p_3()
            .gap_2()
            .child(
                div()
                    .py_4()
                    .px_2()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .text_color(accent)
                    .child("Breast Evidence"),
            )
            .when(!editing, |d| {
                d.child(
                    button(1, true)
                        .justify_center()
                        .child(if self.scope == 3 {
                            "＋ 新建指南"
                        } else {
                            "＋ 新建研究"
                        })
                        .on_click(cx.listener(|s, _, _, cx| {
                            if s.db.is_some() {
                                s.begin(
                                    Card {
                                        guide: s.scope == 3,
                                        ..Card::default()
                                    },
                                    cx,
                                )
                            }
                        })),
                )
                .child(button(53, true).child("智能导入中心").on_click(cx.listener(
                    |s, _, _, cx| {
                        s.center.open = true;
                        s.center.guide = s.scope == 3;
                        cx.notify()
                    },
                )))
                .children(
                    ["临床研究库", "临床指南", "收藏夹", "回收站"]
                        .into_iter()
                        .enumerate()
                        .map(|(j, label)| {
                            let j = [0, 3, 1, 2][j];
                            button(10 + j, self.scope == j)
                                .justify_between()
                                .child(label)
                                .child(
                                    self.cards
                                        .iter()
                                        .filter(|c| c.matches(j, "", ""))
                                        .count()
                                        .to_string(),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.reset(cx);
                                    s.scope = j;
                                    cx.notify()
                                }))
                        }),
                )
                .child(
                    div()
                        .mt_3()
                        .px_3()
                        .text_xs()
                        .text_color(muted)
                        .child("专业标签"),
                )
                .child(column().id("tags").flex_1().overflow_y_scroll().children(
                    tags.into_iter().enumerate().map(|(j, t)| {
                        let tag = t.to_string();
                        button(100 + j, self.tag == t)
                            .flex_shrink_0()
                            .child(div().truncate().child(tag.clone()))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.tag = if s.tag == tag {
                                    String::new()
                                } else {
                                    tag.clone()
                                };
                                cx.notify()
                            }))
                    }),
                ))
            })
            .when(editing, |d| {
                d.child(
                    div()
                        .flex_1()
                        .text_color(muted)
                        .child("编辑中 · 切换页签可继续填写，保存后返回研究库。"),
                )
            })
            .when(!editing, |d| {
                d.child(button(52, false).child("备份与迁移").on_click(cx.listener(
                    |s, _, _, cx| {
                        s.panel.open = true;
                        cx.notify()
                    },
                )))
            })
            .child(div().when(!editing, |d| {
                d.child(
                    button(55, false)
                        .child("设置")
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.center.open = true;
                            s.center.settings = true;
                            cx.notify()
                        })),
                )
            }))
            .child(
                button(2, false)
                    .child(if self.dark {
                        "浅色模式"
                    } else {
                        "深色模式"
                    })
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.dark = !s.dark;
                        cx.notify()
                    })),
            )
            .child(
                div()
                    .px_3()
                    .text_xs()
                    .text_color(muted)
                    .child("本地研究库  ·  0.1.10"),
            );
        let list = column()
            .w(px(225.))
            .flex_shrink_0()
            .p_3()
            .gap_2()
            .border_r_1()
            .border_color(line)
            .child(self.search.clone())
            .child(
                row()
                    .justify_between()
                    .child(format!("{} 条记录", visible.len()))
                    .child(button(3, false).child("清除筛选").on_click(cx.listener(
                        |s, _, _, cx| {
                            s.reset(cx);
                            cx.notify()
                        },
                    ))),
            )
            .child(
                column()
                    .id("studies")
                    .flex_1()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(visible.iter().enumerate().map(|(j, c)| {
                        let id = c.id.clone();
                        button(10000 + j, c.id == self.selected)
                            .h(px(64.))
                            .flex_shrink_0()
                            .child(
                                column()
                                    .w_full()
                                    .gap_1()
                                    .child(div().truncate().child(format!(
                                        "{}{}",
                                        if c.saved { "★ " } else { "" },
                                        c.fields[0]
                                    )))
                                    .child(div().truncate().text_xs().text_color(muted).child(
                                        format!(
                                            "{} · {}",
                                            if c.guide {
                                                "指南"
                                            } else if c.checked() {
                                                "已核对"
                                            } else if c.demo {
                                                "演示"
                                            } else {
                                                "草稿"
                                            },
                                            if c.guide { c.version() } else { &c.fields[1] }
                                        ),
                                    )),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.selected = id.clone();
                                s.tab = 0;
                                cx.notify()
                            }))
                    })),
            );
        let current = self
            .edit
            .as_ref()
            .map(|e| &e.0)
            .or_else(|| visible.iter().copied().find(|c| c.id == self.selected));
        let mut detail = column().flex_1().min_w_0().p_5().gap_3();
        if self.scope == 0 && !editing {
            detail = detail.child(
                row()
                    .justify_between()
                    .border_b_1()
                    .border_color(line)
                    .pb_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("临床研究库"))
                    .child(
                        button(51, true)
                            .child(if self.topics_open {
                                "专题比较  ▴"
                            } else {
                                "专题比较  ▾"
                            })
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.topics_open = !s.topics_open;
                                cx.notify()
                            })),
                    ),
            );
            if self.topics_open {
                detail = detail.child(
                    row().justify_end().child(
                        button(54, false)
                            .bg(side)
                            .child("腋窝管理研究比较（6项）")
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.topics_open = false;
                                s.comparing = true;
                                s.copied = false;
                                cx.notify()
                            })),
                    ),
                );
            }
        }
        if !self.error.is_empty() {
            detail = detail.child(div().text_color(rgb(0xe06848)).child(self.error.clone()));
        }
        if let Some(c) = current {
            let demo = c.demo;
            let owner = c.id.clone();
            let files = self
                .docs
                .iter()
                .filter(|d| d.owner == owner)
                .collect::<Vec<_>>();
            let mut actions = row().gap_1();
            if editing {
                actions =
                    actions
                        .child(button(4, false).child("取消").on_click(cx.listener(
                            |s, _, _, cx| {
                                s.edit = None;
                                s.reload();
                                cx.notify()
                            },
                        )))
                        .child(
                            button(5, true)
                                .child("保存全部")
                                .on_click(cx.listener(|s, _, _, cx| s.save(cx))),
                        );
            } else {
                if !c.deleted {
                    let copy = c.clone();
                    actions = actions.child(
                        button(6, true)
                            .child("编辑")
                            .on_click(cx.listener(move |s, _, _, cx| s.begin(copy.clone(), cx))),
                    );
                }
                for trash in [false, true] {
                    if !trash && c.deleted {
                        continue;
                    }
                    let copy = c.clone();
                    actions = actions.child(
                        button(7 + trash as usize, false)
                            .child(if trash {
                                if c.deleted {
                                    "恢复"
                                } else {
                                    "移入回收站"
                                }
                            } else if c.saved {
                                "取消收藏"
                            } else {
                                "收藏"
                            })
                            .on_click(cx.listener(move |s, _, _, cx| {
                                match s.db.as_ref().unwrap().toggle(&copy, trash) {
                                    Ok(()) => {
                                        s.reload();
                                        if trash {
                                            s.tag.clear();
                                        }
                                    }
                                    Err(e) => s.error = format!("操作失败：{e}"),
                                };
                                cx.notify()
                            })),
                    );
                }
            }
            detail = detail
                .child(
                    row()
                        .justify_between()
                        .child(div().text_color(accent).text_xs().child(if c.checked() {
                            "来源已核对 · 待人工审核"
                        } else if !c.sources.is_empty() {
                            "已修改 · 待复核"
                        } else if demo {
                            "演示 · 未核验"
                        } else {
                            "草稿 · 未核验"
                        }))
                        .child(actions),
                )
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .truncate()
                        .child(if c.id.is_empty() {
                            if c.guide {
                                "新建指南"
                            } else {
                                "新建研究"
                            }
                            .to_string()
                        } else {
                            c.fields[0].clone()
                        }),
                )
                .when(c.guide && !editing && !c.deleted, |d| {
                    let copy = c.clone();
                    d.child(
                        row()
                            .gap_2()
                            .child(button(75, true).child("章节与版本").on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.book = Some(book::Book::new(copy.clone()));
                                    cx.notify()
                                },
                            )))
                            .child(div().flex_1().truncate().text_color(muted).child(format!(
                                "{} · {} 章 · {} 条推荐",
                                c.version(),
                                c.chapters.len() + usize::from(!c.fields[8].is_empty()),
                                c.count_recs() + usize::from(!c.fields[8].is_empty())
                            ))),
                    )
                })
                .child(
                    row().children(
                        (if c.guide { GTABS } else { TABS })
                            .into_iter()
                            .enumerate()
                            .map(|(j, label)| {
                                button(20 + j, self.tab == j)
                                    .child(label)
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.tab = j;
                                        cx.notify()
                                    }))
                            }),
                    ),
                )
                .child(
                    column()
                        .id(("fields", self.tab))
                        .flex_1()
                        .overflow_y_scroll()
                        .when(c.guide && self.tab == 2 && !editing && !c.deleted, |ui| {
                            ui.children(c.chapters.iter().enumerate().map(|(k, section)| {
                                let owner = c.id.clone();
                                row()
                                    .id(("jump", k))
                                    .cursor_pointer()
                                    .p_2()
                                    .flex_shrink_0()
                                    .text_color(accent)
                                    .child(format!(
                                        "{} · {} 条推荐  ›",
                                        section.title,
                                        section.recommendations.len()
                                    ))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if let Some(card) = s.cards.iter().find(|x| x.id == owner) {
                                            let mut view = book::Book::new(card.clone());
                                            view.section = k;
                                            s.book = Some(view);
                                            cx.notify()
                                        }
                                    }))
                            }))
                        })
                        .when(self.tab == 4 && !editing && !c.deleted, |ui| {
                            ui.child(
                                column()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(button(50, true).child("＋ 导入 PDF").on_click(
                                        cx.listener(move |s, _, _, cx| {
                                            if let Some(path) = rfd::FileDialog::new()
                                                .add_filter("PDF", &["pdf"])
                                                .pick_file()
                                            {
                                                match s.db.as_ref().unwrap().import(&owner, &path) {
                                                    Ok(()) => s.reload(),
                                                    Err(e) => s.error = format!("导入失败：{e}"),
                                                }
                                                cx.notify()
                                            }
                                        }),
                                    ))
                                    .children(files.iter().enumerate().map(|(j, file)| {
                                        let id = file.id;
                                        column()
                                            .gap_1()
                                            .child(div().child(file.name.clone()))
                                            .child(
                                                row()
                                                    .justify_between()
                                                    .when(!file.hidden, |d| {
                                                        d.child(
                                                            button(50000 + j * 2, true)
                                                                .child(format!(
                                                                    "阅读 · {} 页",
                                                                    file.pages
                                                                ))
                                                                .on_click(cx.listener(
                                                                    move |s, _, _, cx| {
                                                                        s.read_page(id, 1, cx)
                                                                    },
                                                                )),
                                                        )
                                                    })
                                                    .child(
                                                        button(50001 + j * 2, false)
                                                            .child(if file.hidden {
                                                                "恢复附件"
                                                            } else {
                                                                "归档附件"
                                                            })
                                                            .on_click(cx.listener(
                                                                move |s, _, _, cx| {
                                                                    match s
                                                                        .db
                                                                        .as_ref()
                                                                        .unwrap()
                                                                        .hide(id)
                                                                    {
                                                                        Ok(()) => s.reload(),
                                                                        Err(e) => {
                                                                            s.error = e.to_string()
                                                                        }
                                                                    }
                                                                    cx.notify()
                                                                },
                                                            )),
                                                    ),
                                            )
                                    })),
                            )
                        })
                        .children(
                            (if c.guide { GUIDE } else { ROWS })[self.tab]
                                .into_iter()
                                .enumerate()
                                .map(|(j, label)| {
                                    let k = self.tab * 4 + j;
                                    let d = column()
                                        .gap_1()
                                        .py_2()
                                        .border_b_1()
                                        .border_color(line)
                                        .flex_shrink_0()
                                        .child(div().text_xs().text_color(muted).child(label));
                                    if let Some((_, fields)) = &self.edit {
                                        d.child(fields[k].clone())
                                    } else {
                                        let mut d = d;
                                        for (j, (_, original, title, url)) in
                                            c.sources.iter().enumerate().filter(|(_, v)| v.0 == k)
                                        {
                                            let url = url.clone();
                                            let caption = if original == &c.fields[k] {
                                                format!("↗ {title}")
                                            } else {
                                                format!("已改动 · 原始出处 ↗ {title}")
                                            };
                                            d = d.child(
                                                div()
                                                    .id(("source", j))
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(accent)
                                                    .child(caption)
                                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                                            );
                                        }
                                        if !c.deleted {
                                            for f in files.iter().filter(|f| !f.hidden) {
                                                for &(_, page) in
                                                    f.links.iter().filter(|(idx, _)| *idx == k)
                                                {
                                                    let id = f.id;
                                                    d = d.child(
                                                        row()
                                                            .id(SharedString::from(format!(
                                                                "cite-{id}-{page}-{k}"
                                                            )))
                                                            .cursor_pointer()
                                                            .text_color(accent)
                                                            .text_xs()
                                                            .child(div().truncate().child(format!(
                                                                "查看第 {page} 页 · {}",
                                                                f.name
                                                            )))
                                                            .on_click(cx.listener(
                                                                move |s, _, _, cx| {
                                                                    s.read_page(id, page, cx)
                                                                },
                                                            )),
                                                    );
                                                }
                                            }
                                        }
                                        d.child(if c.fields[k].is_empty() {
                                            div().text_color(muted).child("尚未录入")
                                        } else {
                                            div().child(c.fields[k].clone())
                                        })
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("仅供资料整理，未核验内容不能用于临床决策。"),
                );
        } else {
            detail = detail.child(div().text_color(muted).child(if self.scope == 1 {
                "没有匹配的收藏"
            } else {
                if self.scope == 3 {
                    "点击左上角「新建指南」，保存后可在「原文」导入 PDF。"
                } else {
                    "没有匹配的记录"
                }
            }));
        }
        div()
            .size_full()
            .flex()
            .bg(paper)
            .text_color(ink)
            .font_family("Microsoft YaHei")
            .text_sm()
            .when(!editing, |d| {
                d.on_drop(cx.listener(|s, p: &ExternalPaths, _, cx| {
                    s.center.open = true;
                    s.center.guide = s.scope == 3;
                    s.center.detail = None;
                    s.batch(0, p.paths().to_vec(), cx);
                }))
            })
            .child(nav)
            .when(!editing, |d| d.child(list))
            .child(detail)
    }
}

fn palette(dark: bool) -> [Rgba; 7] {
    if dark {
        [
            0x192327, 0x131c20, 0xe6efee, 0xa7babd, 0x74daca, 0x233e40, 0x314146,
        ]
    } else {
        [
            0xffffff, 0xf4f7f7, 0x19323b, 0x586f78, 0x006d65, 0xe1f3ef, 0xe1e9e9,
        ]
    }
    .map(rgb)
}
fn reconcile(visible: &[&Card], selected: &mut String, tab: &mut usize) {
    if !visible.iter().any(|c| c.id == *selected) {
        *selected = visible.first().map(|c| c.id.clone()).unwrap_or_default();
        *tab = 0;
    }
}
#[cfg(test)]
mod navigation_tests {
    use super::{Card, palette, reconcile};
    #[test]
    fn selection_empty_favorites_and_theme() {
        let a = Card {
            id: "a".into(),
            ..Default::default()
        };
        let b = Card {
            id: "b".into(),
            ..Default::default()
        };
        let mut id = "a".to_string();
        let mut tab = 3;
        reconcile(&[&b], &mut id, &mut tab);
        assert_eq!(id, "b");
        assert_eq!(tab, 0);
        let saved: Vec<_> = [&a, &b]
            .into_iter()
            .filter(|c| c.matches(1, "", ""))
            .collect();
        reconcile(&saved, &mut id, &mut tab);
        assert!(id.is_empty());
        let light = palette(false);
        let dark = palette(true);
        assert_ne!(light[0], dark[0]);
        assert_ne!(light[2], dark[2]);
        assert_eq!(light, palette(false));
    }
}
