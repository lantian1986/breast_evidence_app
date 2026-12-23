use super::{Desk, NAMES, column, row};
use gpui::{ClipboardItem, Context, Div, FontWeight, Rgba, div, prelude::*, px};
const DATA: &str = include_str!("../evidence/comparison.txt");
const TITLES: [&str; 5] = [
    "入组标准",
    "Baseline 基线",
    "手术方式",
    "放疗方案",
    "研究结果",
];
const ARMS: [(&str, &str); 6] = [
    ("仅 SLND", "追加 ALND"),
    ("ALND", "腋窝放疗"),
    ("仅 SLNB", "追加 ALND"),
    ("不追加治疗", "清扫或放疗"),
    ("SLNB", "无腋窝手术"),
    ("无腋窝手术", "SLNB"),
];
const NOTES: [&str; 5] = [
    "前四项比较前哨阳性后的处理，后两项比较能否省略前哨活检。",
    "总体值与分组值分别标注。ITT 为意向治疗集，PP 为符合方案集。",
    "SLNB 为前哨淋巴结活检，SLND 为前哨淋巴结切除，ALND 为腋窝清扫。",
    "各研究照射部位和统计分母不同。未核对不代表未治疗。",
    "生存率与复发率不可直接排名。注意 HR 方向、区间水平、随访时间和会议摘要标记。",
];
fn records(section: usize) -> impl Iterator<Item = Vec<&'static str>> {
    DATA.lines()
        .map(|line| line.split('|').collect::<Vec<_>>())
        .filter(move |v| v[0].parse::<usize>() == Ok(section))
}
fn active(mask: u8) -> Vec<usize> {
    (0..6).filter(|i| mask & (1 << i) != 0).collect()
}
fn copy_table(mask: u8, section: usize) -> String {
    let cols = active(mask);
    let mut text = format!("{} · V0.1.5 核对快照（待人工审核）", TITLES[section]);
    for &i in &cols {
        text.push_str(&format!(
            "\t{}（A {} / B {}）",
            NAMES[i], ARMS[i].0, ARMS[i].1
        ))
    }
    for r in records(section) {
        text.push_str(&format!("\n{}", r[1]));
        for &i in &cols {
            text.push('\t');
            text.push_str(r[i + 2]);
        }
    }
    text.push_str(&format!("\n说明\t{}", NOTES[section]));
    text
}
impl Desk {
    pub fn compare_view(&self, colors: [Rgba; 7], cx: &mut Context<Self>) -> Div {
        let [paper, side, ink, muted, accent, tint, line] = colors;
        let sec = self.section;
        let cols = active(self.mask);
        let chip = |id: usize, selected: bool, label: &str| {
            row()
                .id(("cmp", id))
                .h(px(32.))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .bg(if selected { tint } else { side })
                .text_color(if selected { accent } else { ink })
                .hover(move |s| s.bg(tint))
                .child(label.to_string())
        };
        let header = row()
            .justify_between()
            .child(
                row()
                    .gap_3()
                    .child(
                        chip(0, false, "‹ 返回").on_click(cx.listener(|s, _, _, cx| {
                            s.comparing = false;
                            cx.notify()
                        })),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("腋窝研究比较"),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .text_xs()
                            .child("V0.1.5 来源快照 · 独立于个人修改 · 待人工审核"),
                    ),
            )
            .child(
                chip(
                    1,
                    true,
                    if self.copied {
                        "已复制"
                    } else {
                        "复制本页表格"
                    },
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_table(s.mask, s.section)));
                    s.copied = true;
                    cx.notify()
                })),
            );
        let presets = row()
            .gap_2()
            .children(
                [
                    ("全部六项", 63u8),
                    ("前哨阳性后处理", 15),
                    ("省略前哨活检", 48),
                ]
                .into_iter()
                .enumerate()
                .map(|(j, (label, bits))| {
                    chip(2 + j, self.mask == bits, label).on_click(cx.listener(
                        move |s, _, _, cx| {
                            s.mask = bits;
                            s.copied = false;
                            cx.notify()
                        },
                    ))
                }),
            )
            .child(
                div()
                    .text_color(muted)
                    .text_xs()
                    .child(format!("已选 {} 项 · 点击研究名可增减列", cols.len())),
            );
        let selector = row()
            .gap_1()
            .children(NAMES.iter().enumerate().map(|(i, &name)| {
                let on = cols.contains(&i);
                chip(
                    10 + i,
                    on,
                    &format!("{} {name}", if on { "✓" } else { "+" }),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    let new = s.mask ^ (1 << i);
                    if new != 0 {
                        s.mask = new;
                        s.copied = false;
                        cx.notify()
                    }
                }))
            }));
        let tabs = row()
            .gap_2()
            .children(TITLES.iter().enumerate().map(|(i, t)| {
                chip(20 + i, sec == i, t).on_click(cx.listener(move |s, _, _, cx| {
                    s.section = i;
                    s.copied = false;
                    cx.notify()
                }))
            }));
        let cell = || {
            column()
                .flex_1()
                .min_w_0()
                .p_2()
                .border_l_1()
                .border_color(line)
        };
        let left = || {
            div()
                .w(px(104.))
                .flex_shrink_0()
                .p_2()
                .font_weight(FontWeight::SEMIBOLD)
        };
        let head = div()
            .flex()
            .bg(tint)
            .flex_shrink_0()
            .child(
                left()
                    .child("组别顺序")
                    .child(div().text_xs().mt_1().child("A / B")),
            )
            .children(cols.iter().map(|&i| {
                cell()
                    .gap_1()
                    .child(
                        div()
                            .text_color(accent)
                            .font_weight(FontWeight::BOLD)
                            .child(if i == 0 { "Z0011" } else { NAMES[i] }),
                    )
                    .child(div().text_xs().child(format!("A  {}", ARMS[i].0)))
                    .child(div().text_xs().child(format!("B  {}", ARMS[i].1)))
            }));
        let body = column()
            .id(("comparison", sec * 64 + self.mask as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(records(sec).enumerate().map(|(j, v)| {
                div()
                    .flex()
                    .flex_shrink_0()
                    .bg(if j % 2 == 0 { paper } else { side })
                    .border_b_1()
                    .border_color(line)
                    .child(left().child(v[1]))
                    .children(cols.iter().map(|&i| cell().child(div().child(v[2 + i]))))
            }))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .child(left().child("原始出处"))
                    .children(cols.iter().map(|&i| {
                        let mut urls = std::collections::BTreeSet::new();
                        let mut d = cell().gap_2().text_xs().text_color(accent);
                        for line in include_str!("../evidence/axilla.tsv").lines() {
                            let parts: Vec<_> = line.split('\t').collect();
                            if parts[0].parse::<usize>() != Ok(i) {
                                continue;
                            }
                            for pair in parts[3..].chunks_exact(2) {
                                let url = pair[1];
                                if urls.insert(url) {
                                    d = d.child(
                                        div()
                                            .id(("link", 100 * i + urls.len()))
                                            .cursor_pointer()
                                            .child(format!("↗ {}", pair[0]))
                                            .on_click(move |_, _, cx| cx.open_url(url)),
                                    );
                                }
                            }
                        }
                        d
                    })),
            );
        column()
            .size_full()
            .font_family("Microsoft YaHei")
            .text_sm()
            .bg(paper)
            .text_color(ink)
            .p_3()
            .gap_2()
            .child(header)
            .child(presets)
            .child(selector)
            .child(tabs)
            .child(div().text_xs().text_color(muted).child(NOTES[sec]))
            .child(
                column()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(line)
                    .child(head)
                    .child(body),
            )
    }
}
#[test]
fn matrix_integrity() {
    assert_eq!(DATA.lines().count(), 27);
    for k in 0..5 {
        assert!(records(k).count() >= 4);
        for row in records(k) {
            assert_eq!(row.len(), 8);
            assert!(row.iter().all(|v| !v.is_empty()));
        }
        for mask in 1..64 {
            let t = copy_table(mask, k);
            for line in t.lines().take(1 + records(k).count()) {
                assert_eq!(line.split('\t').count(), active(mask).len() + 1);
            }
        }
    }
    assert!(copy_table(48, 4).contains("97.7% / 98.0%\t5 年 iDFS 91.9% / 91.7%"));
    assert!(!copy_table(15, 4).contains("INSEMA"));
}
