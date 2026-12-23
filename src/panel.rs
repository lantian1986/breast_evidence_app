use super::*;
use crate::backup::{self, Prepared};
#[derive(Default)]
pub struct Panel {
    pub open: bool,
    pub busy: bool,
    pub status: String,
    pub pending: Option<Prepared>,
}
impl Desk {
    fn manage(&mut self, action: usize, cx: &mut Context<Self>) {
        let base = backup::root();
        let pick = rfd::FileDialog::new().set_directory(&base);
        let selected = match action {
            0 => pick.set_title("选择备份保存位置").pick_folder(),
            1 => pick
                .set_title("选择要恢复的备份")
                .add_filter("Breast Evidence", &["bebak"])
                .pick_file(),
            2 => pick
                .set_title("选择旧版 data 文件夹，内含两个数据库")
                .pick_folder(),
            _ => Some(base.join("data")),
        };
        let Some(path) = selected else { return };
        self.panel.busy = true;
        self.panel.status = "正在创建快照并校验，请勿关闭程序或拔出存储设备…".into();
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let run = || -> Fallible<(String, Option<Prepared>)> {
                if action == 0 {
                    return Ok((backup::export(&base, &path)?, None));
                }
                let p = backup::prepare(&base, &path)?;
                if action == 3 {
                    return Ok((format!("当前数据库及附件校验通过。{}", p.summary), None));
                }
                Ok((
                    format!(
                        "已验证：{}\n{}\n确认将整库替换当前数据，不合并。原目录将保留用于回退。",
                        path.display(),
                        p.summary
                    ),
                    Some(p),
                ))
            };
            run().map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.panel.busy = false;
                match result {
                    Ok((text, p)) => {
                        s.panel.status = text;
                        s.panel.pending = p;
                    }
                    Err(e) => s.panel.status = format!("操作未完成，当前库未替换。{e}"),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn confirm_restore(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.panel.pending.take() else {
            return;
        };
        let base = backup::root();
        self.db.take();
        let result = backup::install(&base, p);
        self.panel.status = match result {
            Ok(old) => format!(
                "恢复完成。原数据保存在下方目录，可用「迁移旧目录」回退。\n{}",
                old.display()
            ),
            Err(e) => format!("切换失败：{e}"),
        };
        self.cards.clear();
        self.docs.clear();
        self.selected.clear();
        self.scope = 0;
        self.reset(cx);
        let data = base.join("data");
        if data.exists() {
            match Store::open(&data) {
                Ok(db) => {
                    self.db = Some(db);
                    self.reload()
                }
                Err(e) => self.error = e.to_string(),
            }
        } else {
            self.error = "请重启程序恢复原目录".into()
        }
        cx.notify()
    }
    pub fn panel_view(&self, colors: [Rgba; 7], cx: &mut Context<Self>) -> Div {
        let [paper, side, ink, muted, accent, tint, line] = colors;
        let btn = |i: usize, label: &str| {
            row()
                .id(("manage", i))
                .px_3()
                .h(px(34.))
                .bg(tint)
                .text_color(accent)
                .rounded_md()
                .cursor_pointer()
                .hover(move |d| d.bg(line))
                .child(label.to_owned())
        };
        let mut view = column()
            .size_full()
            .bg(side)
            .text_color(ink)
            .text_sm()
            .font_family("Microsoft YaHei")
            .p_5()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("备份与迁移"),
                    )
                    .when(!self.panel.busy && self.panel.pending.is_none(), |d| {
                        d.child(btn(9, "返回研究库").on_click(cx.listener(|s, _, _, cx| {
                            s.panel.open = false;
                            cx.notify()
                        })))
                    }),
            )
            .child(div().text_color(muted).child(format!(
                "当前目录   {}",
                backup::root().join("data").display()
            )));
        if !self.error.is_empty() {
            view = view.child(div().text_color(rgb(0xd16548)).child(self.error.clone()))
        }
        if let Some(_) = &self.panel.pending {
            view = view.child(
                row()
                    .gap_3()
                    .child(btn(6, "取消").on_click(cx.listener(|s, _, _, cx| {
                        s.panel.pending = None;
                        s.panel.status = "已取消，原数据未变。".into();
                        cx.notify()
                    })))
                    .child(
                        btn(7, "确认替换当前库")
                            .on_click(cx.listener(|s, _, _, cx| s.confirm_restore(cx))),
                    ),
            );
        } else if !self.panel.busy {
            view=view.child(column().id("tools").flex_1().min_h_0().overflow_y_scroll().gap_2().children([
 ("创建备份","将两个数据库和全部托管 PDF 保存为一个 .bebak 文件，完成后自动回读。"),
 ("恢复备份","选择可信的 .bebak，先检查完整性并预览内容，再确认替换。"),
 ("迁移旧目录","选择旧版的 data 文件夹。先关闭旧版应用，源目录保持不变。"),
 ("检查当前库","检查数据库结构、外键、PDF 内容校验值与页码范围。")
 ].into_iter().enumerate().map(|(i,(label,info))|
 row().flex_shrink_0().bg(paper).rounded_md().p_3().gap_4().child(btn(i,label).on_click(cx.listener(move|s,_,_,cx|s.manage(i,cx)))).child(div().flex_1().child(info)))));
        }
        view.child(
            div()
                .p_3()
                .bg(paper)
                .rounded_md()
                .child(if self.panel.status.is_empty() {
                    "换机时，在旧电脑创建备份，将便携包和备份分别复制到新电脑，再打开新版恢复。"
                        .to_string()
                } else {
                    self.panel.status.clone()
                }),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child("备份未加密，含个人收藏及原文。请妥善保管，不要随程序分发。"),
        )
    }
}
