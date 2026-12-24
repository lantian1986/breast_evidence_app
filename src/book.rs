use super::*;
use library::guide::{Chapter, Recommendation};
const LABELS: [&str; 8] = [
    "适用场景",
    "推荐意见（必填）",
    "推荐强度",
    "证据等级",
    "例外与限制",
    "支持研究（简称或 NCT）",
    "原文位置 / 表号",
    "PDF 页码（从 1 开始）",
];
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Browse,
    Chapter(Option<usize>),
    Rec(Option<usize>),
    Remove(Option<usize>),
    Version,
    History,
}
pub struct Book {
    card: Card,
    pub section: usize,
    mode: Mode,
    inputs: Vec<Entity<TextInput>>,
    pdf: String,
    msg: String,
}
fn hash(d: &Document) -> String {
    d.path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}
fn values(r: &Recommendation) -> [String; 8] {
    [
        r.scenario.clone(),
        r.text.clone(),
        r.strength.clone(),
        r.grade.clone(),
        r.limits.clone(),
        r.studies.clone(),
        r.location.clone(),
        r.page.map(|p| p.to_string()).unwrap_or_default(),
    ]
}
impl Book {
    pub fn new(c: Card) -> Self {
        Self {
            card: c,
            section: 0,
            mode: Mode::Browse,
            inputs: vec![],
            pdf: String::new(),
            msg: String::new(),
        }
    }
    fn enter(&mut self, m: Mode, cx: &mut Context<Desk>) {
        self.mode = m;
        self.msg.clear();
        self.pdf.clear();
        let vals = match m {
            Mode::Chapter(i) => vec![
                i.map(|k| self.card.chapters[k].title.clone())
                    .unwrap_or_default(),
            ],
            Mode::Version => vec![String::new(), String::new()],
            Mode::Rec(i) => {
                let rec = i
                    .map(|k| self.card.chapters[self.section].recommendations[k].clone())
                    .unwrap_or_default();
                self.pdf = rec.pdf.clone();
                values(&rec).to_vec()
            }
            _ => vec![],
        };
        self.inputs = vals.iter().map(|s| field(s, "请输入", cx)).collect();
        cx.notify()
    }
}
impl Desk {
    fn apply_book(&mut self, cx: &mut Context<Self>) {
        let b = self.book.as_mut().unwrap();
        let vals: Vec<_> = b
            .inputs
            .iter()
            .map(|v| v.read(cx).content.trim().to_string())
            .collect();
        let mut c = b.card.clone();
        let mut idx = b.section;
        let result = (|| -> Fallible<String> {
            match b.mode {
                Mode::Chapter(n) => {
                    if let Some(j) = n {
                        c.chapters[j].title = vals[0].clone()
                    } else {
                        idx = c.chapters.len();
                        c.chapters.push(Chapter {
                            title: vals[0].clone(),
                            ..Default::default()
                        })
                    }
                }
                Mode::Remove(o) => {
                    if let Some(k) = o {
                        c.chapters[idx].recommendations.remove(k);
                    } else {
                        c.chapters.remove(idx);
                        idx = idx.min(c.chapters.len().saturating_sub(1));
                    }
                }
                Mode::Rec(n) => {
                    let page = if vals[7].is_empty() {
                        None
                    } else {
                        let p = vals[7].parse::<usize>().map_err(|_| "页码必须是正整数")?;
                        let doc = self
                            .docs
                            .iter()
                            .find(|d| d.owner == c.id && !d.hidden && hash(d) == b.pdf)
                            .ok_or("请先选择已关联的 PDF")?;
                        if p == 0 || p > doc.pages {
                            return Err(format!("页码应在 1 至 {} 之间", doc.pages).into());
                        }
                        Some(p)
                    };
                    let r = Recommendation {
                        scenario: vals[0].clone(),
                        text: vals[1].clone(),
                        strength: vals[2].clone(),
                        grade: vals[3].clone(),
                        limits: vals[4].clone(),
                        studies: vals[5].clone(),
                        location: vals[6].clone(),
                        page,
                        pdf: if page.is_some() {
                            b.pdf.clone()
                        } else {
                            String::new()
                        },
                    };
                    let items = &mut c.chapters[idx].recommendations;
                    if let Some(j) = n {
                        items[j] = r
                    } else {
                        items.push(r)
                    }
                }
                Mode::Version => {
                    if vals[0].is_empty() {
                        return Err("请填写新版本号".into());
                    }
                    if self.cards.iter().any(|x| {
                        x.guide
                            && x.series == c.series
                            && x.fields[3].eq_ignore_ascii_case(&vals[0])
                    }) {
                        return Err("版本号已存在，请同时检查回收站".into());
                    }
                    c = c.next_version(&vals[0], &vals[1]);
                }
                _ => return Err("请选择操作".into()),
            }
            c.validate_chapters()?;
            Ok(self.db.as_mut().unwrap().save(&c)?)
        })();
        match result {
            Err(e) => b.msg = e.to_string(),
            Ok(id) => {
                self.reload();
                self.selected = id.clone();
                if let Some(card) = self.cards.iter().find(|c| c.id == id) {
                    let mut fresh = Book::new(card.clone());
                    fresh.section = idx;
                    fresh.msg = "已保存".into();
                    self.book = Some(fresh)
                }
            }
        }
        cx.notify();
    }
    pub fn book_view(&self, palette: [Rgba; 7], cx: &mut Context<Self>) -> Div {
        let [paper, side, ink, muted, accent, tint, line] = palette;
        let b = self.book.as_ref().unwrap();
        let c = &b.card;
        let idx = b.section;
        let btn = |id: usize, t: &str, on: bool| {
            row()
                .id(("book", id))
                .cursor_pointer()
                .flex_shrink_0()
                .h(px(34.))
                .px_2()
                .rounded_md()
                .bg(if on { tint } else { side })
                .text_color(if on { accent } else { ink })
                .hover(move |s| s.bg(tint))
                .child(t.to_string())
        };
        let act = |id: usize, t: &str, on: bool, m: Mode| {
            btn(id, t, on)
                .on_click(cx.listener(move |s, _, _, cx| s.book.as_mut().unwrap().enter(m, cx)))
        };
        let browsing = b.mode == Mode::Browse;
        let legacy = !c.fields[8].is_empty();
        let ui = column()
            .size_full()
            .p_4()
            .gap_3()
            .bg(side)
            .text_color(ink)
            .font_family("Microsoft YaHei")
            .text_sm()
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("{}   ·   {}", c.fields[0], c.version())),
                    )
                    .when(browsing, |d| {
                        d.child(act(1, "版本历史", false, Mode::History))
                            .child(act(2, "另存新版", true, Mode::Version))
                            .child(btn(3, "返回指南", false).on_click(cx.listener(
                                |s, _, _, cx| {
                                    let b = s.book.take().unwrap();
                                    s.scope = 3;
                                    s.reset(cx);
                                    s.selected = b.card.id;
                                    cx.notify()
                                },
                            )))
                    })
                    .when(!browsing, |d| {
                        d.child(act(
                            4,
                            if b.mode == Mode::History {
                                "返回章节"
                            } else {
                                "取消"
                            },
                            false,
                            Mode::Browse,
                        ))
                        .when(b.mode != Mode::History, |d| {
                            d.child(
                                btn(
                                    5,
                                    if matches!(b.mode, Mode::Remove(_)) {
                                        "确认删除"
                                    } else {
                                        "保存"
                                    },
                                    true,
                                )
                                .on_click(cx.listener(|s, _, _, cx| s.apply_book(cx))),
                            )
                        })
                    }),
            )
            .when(!b.msg.is_empty(), |d| {
                d.child(div().text_color(accent).child(b.msg.clone()))
            });
        let content = column()
            .id(("content", idx))
            .bg(paper)
            .p_4()
            .rounded_lg()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3();
        if b.mode == Mode::History {
            return ui.child(
                content
                    .child("版本历史 · 按建档时间倒序，点击打开对应版本。旧版不会被新版覆盖。")
                    .children(
                        self.cards
                            .iter()
                            .enumerate()
                            .filter(|(_, x)| x.guide && !x.deleted && x.series == c.series)
                            .map(|(i, x)| {
                                let copy = x.clone();
                                column()
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(line)
                                    .pb_3()
                                    .gap_2()
                                    .child(
                                        row()
                                            .gap_3()
                                            .child(
                                                btn(200 + i, x.version(), x.id == c.id).on_click(
                                                    cx.listener(move |s, _, _, cx| {
                                                        s.selected = copy.id.clone();
                                                        s.book = Some(Book::new(copy.clone()));
                                                        cx.notify()
                                                    }),
                                                ),
                                            )
                                            .child(format!(
                                                "{} 章 · {} 条推荐",
                                                x.chapters.len()
                                                    + usize::from(!x.fields[8].is_empty()),
                                                x.count_recs()
                                                    + usize::from(!x.fields[8].is_empty())
                                            )),
                                    )
                                    .child(format!(
                                        "基于 {}   更新日期 {}",
                                        if x.fields[14].is_empty() {
                                            "—"
                                        } else {
                                            &x.fields[14]
                                        },
                                        x.fields[12]
                                    ))
                                    .child(format!("更新说明  {}", x.fields[13]))
                                    .when(x.id != c.id, |d| {
                                        d.child(div().text_color(muted).child(c.difference(x)))
                                    })
                            }),
                    ),
            );
        }
        if !browsing {
            let labels: &[&str] = match b.mode {
                Mode::Chapter(_) => &["章节名称"],
                Mode::Version => &["新版本号（必填）", "本版更新说明"],
                Mode::Rec(_) => &LABELS,
                _ => &[],
            };
            return ui.child(content
 .when(b.mode==Mode::Version,|d|d.child("复制当前章节和推荐作为新草稿。原有 PDF、页码、原文位置和审核记录不会复制。"))
 .when(matches!(b.mode,Mode::Remove(_)),|d|d.child(format!("确定删除「{}」吗？此操作不能撤销。",match b.mode{Mode::Remove(Some(k))=>c.chapters[idx].recommendations[k].text.clone(),_=>format!("{}及其全部 {} 条推荐",c.chapters[idx].title,c.chapters[idx].recommendations.len())})))
 .children(b.inputs.iter().enumerate().map(|(j,input)|column().gap_1().flex_shrink_0().child(div().text_color(muted).child(labels[j])).child(input.clone())))
 .when(matches!(b.mode,Mode::Rec(_)),|d|d.child("页码可选。填写时请在下方选择原文，清空页码即可解除关联。")
 .children(self.docs.iter().filter(|v|v.owner==c.id&&!v.hidden).enumerate().map(|(k,v)|{
 let h=hash(v);btn(300+k,&format!("{} · {} 页",v.name,v.pages),h==b.pdf).on_click(cx.listener(move|s,_,_,cx|{s.book.as_mut().unwrap().pdf=h.clone();cx.notify()}))
 }))));
        }
        let nav = column()
            .w(px(225.))
            .flex_shrink_0()
            .gap_2()
            .child(
                row()
                    .justify_between()
                    .child(format!(
                        "{} 章 · {} 条",
                        c.chapters.len() + usize::from(legacy),
                        c.count_recs() + usize::from(legacy)
                    ))
                    .child(act(6, "＋ 章节", true, Mode::Chapter(None))),
            )
            .child(
                column()
                    .flex_1()
                    .id("chapters")
                    .overflow_y_scroll()
                    .gap_1()
                    .when(legacy, |d| {
                        d.child(btn(7, "卡片推荐 · 1", idx == c.chapters.len()).on_click(
                            cx.listener(|s, _, _, cx| {
                                let b = s.book.as_mut().unwrap();
                                b.section = b.card.chapters.len();
                                cx.notify()
                            }),
                        ))
                    })
                    .children(c.chapters.iter().enumerate().map(|(k, ch)| {
                        row()
                            .id(("chapter", k))
                            .p_2()
                            .flex_shrink_0()
                            .rounded_md()
                            .cursor_pointer()
                            .justify_between()
                            .when(idx == k, |d| d.bg(tint).text_color(accent))
                            .hover(move |s| s.bg(tint))
                            .child(div().min_w_0().flex_1().truncate().child(ch.title.clone()))
                            .child(ch.recommendations.len().to_string())
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let b = s.book.as_mut().unwrap();
                                b.section = k;
                                b.msg.clear();
                                cx.notify()
                            }))
                    })),
            );
        let body = if let Some(ch) = c.chapters.get(idx) {
            content
                .child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .child(ch.title.clone()),
                        )
                        .child(act(8, "重命名", false, Mode::Chapter(Some(idx))))
                        .child(act(9, "删除章", false, Mode::Remove(None)))
                        .child(act(10, "＋ 推荐", true, Mode::Rec(None))),
                )
                .when(ch.recommendations.is_empty(), |d| {
                    d.child("本章尚无推荐。点击右上角「＋ 推荐」开始录入。")
                })
                .children(ch.recommendations.iter().enumerate().map(|(k, r)| {
                    let page = r.page.unwrap_or_default();
                    let doc = self
                        .docs
                        .iter()
                        .find(|v| v.owner == c.id && !v.hidden && hash(v) == r.pdf)
                        .map(|d| d.id);
                    column()
                        .gap_2()
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(line)
                        .py_3()
                        .child(
                            row()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(accent)
                                        .child(format!("{:02}   {}", k + 1, r.scenario)),
                                )
                                .child(act(1000 + 3 * k, "编辑", false, Mode::Rec(Some(k))))
                                .child(act(1001 + 3 * k, "删除", false, Mode::Remove(Some(k)))),
                        )
                        .child(r.text.clone())
                        .child(div().text_color(accent).child(format!(
                            "推荐强度  {}     证据等级  {}",
                            if r.strength.is_empty() {
                                "—"
                            } else {
                                &r.strength
                            },
                            if r.grade.is_empty() { "—" } else { &r.grade }
                        )))
                        .children(
                            [
                                ("限制", &r.limits),
                                ("支持研究", &r.studies),
                                ("出处", &r.location),
                            ]
                            .into_iter()
                            .filter(|(_, v)| !v.is_empty())
                            .map(|(label, v)| {
                                div().text_color(muted).child(format!("{label}   {v}"))
                            }),
                        )
                        .children(
                            self.cards
                                .iter()
                                .filter(|t| {
                                    !t.guide
                                        && !t.deleted
                                        && r.studies.split([',', '，', '、', ';', '；']).any(|v| {
                                            !v.trim().is_empty()
                                                && (t.fields[0].eq_ignore_ascii_case(v.trim())
                                                    || t.fields[2].eq_ignore_ascii_case(v.trim()))
                                        })
                                })
                                .map(|trial| {
                                    let id = trial.id.clone();
                                    div()
                                        .id(SharedString::from(format!("trial-{k}-{id}")))
                                        .text_color(accent)
                                        .cursor_pointer()
                                        .child(format!("↗ 打开研究  {}", trial.fields[0]))
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.book = None;
                                            s.scope = 0;
                                            s.reset(cx);
                                            s.selected = id.clone();
                                            cx.notify()
                                        }))
                                }),
                        )
                        .when_some(doc, |d, id| {
                            d.child(
                                btn(1002 + 3 * k, &format!("查看原文 · 第 {page} 页"), true)
                                    .on_click(
                                        cx.listener(move |s, _, _, cx| s.read_page(id, page, cx)),
                                    ),
                            )
                        })
                        .when(page > 0 && doc.is_none(), |d| {
                            d.child("关联 PDF 已归档或不可用")
                        })
                }))
        } else if legacy {
            content
                .child("卡片推荐 · 保留原字段和原文关联，返回指南卡片可编辑或查看原文。")
                .children(
                    (8..12).map(|k| div().child(format!("{}   {}", GUIDE[2][k - 8], c.fields[k]))),
                )
        } else {
            content
                .child("点击左侧「＋ 章节」，再为每章添加推荐。PDF 请在指南卡片的「原文」中导入。")
        };
        ui.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(nav)
                .child(body),
        )
    }
}
