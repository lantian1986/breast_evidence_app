use super::*;
use std::sync::Arc;
pub struct Reader {
    pub doc: Document,
    pub page: usize,
    pub jump: Entity<TextInput>,
    pub width: f32,
    pub picture: Option<(Arc<RenderImage>, f32)>,
    pub generation: usize,
}
impl Desk {
    pub fn read_page(&mut self, id: i64, page: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.iter().find(|d| d.id == id).cloned() else {
            return;
        };
        if page < 1 || page > doc.pages {
            self.error = format!("请输入 1 至 {} 的页码", doc.pages);
            cx.notify();
            return;
        }
        self.error.clear();
        let path = doc.path.clone();
        self.generation += 1;
        let generation = self.generation;
        let width = self.reader.as_ref().map_or(640., |r| r.width);
        self.reader = Some(Reader {
            doc,
            page,
            jump: field(&page.to_string(), "页码", cx),
            width,
            picture: None,
            generation,
        });
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { raster(&path, page) });
        cx.spawn(async move |this, cx| {
            let output = job.await;
            let _ = this.update(cx, |s, cx| {
                if let Some(r) = s.reader.as_mut().filter(|r| r.generation == generation) {
                    match output {
                        Ok(buf) => {
                            let ratio = buf.height() as f32 / buf.width() as f32;
                            r.picture = Some((
                                Arc::new(RenderImage::new(vec![image::Frame::new(buf)])),
                                ratio,
                            ));
                        }
                        Err(e) => s.error = format!("读取失败：{e}"),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn reader_view(&self, cx: &mut Context<Self>) -> Div {
        let r = self.reader.as_ref().unwrap();
        let doc = &r.doc;
        let id = doc.id;
        let p = r.page;
        let n = doc.pages;
        let card = self.cards.iter().find(|c| c.id == doc.owner).unwrap();
        let labels = if card.guide { GUIDE } else { ROWS };
        let b = |id: usize, t: &str| {
            row()
                .id(("pdf", id))
                .px_2()
                .h(px(32.))
                .rounded_md()
                .cursor_pointer()
                .bg(rgb(0xe1f3ef))
                .text_color(rgb(0x006d65))
                .hover(|d| d.bg(rgb(0xbde6dd)))
                .child(t.to_string())
        };
        let bar = row()
            .gap_2()
            .px_3()
            .h(px(54.))
            .flex_shrink_0()
            .bg(rgb(0xffffff))
            .child(b(0, "返回").on_click(cx.listener(|s, _, _, cx| {
                s.reader = None;
                s.error.clear();
                cx.notify()
            })))
            .child(div().flex_1().min_w_0().truncate().child(doc.name.clone()))
            .child(b(1, "上一页").on_click(cx.listener(move |s, _, _, cx| {
                if p > 1 {
                    s.read_page(id, p - 1, cx)
                }
            })))
            .child(div().w(px(60.)).child(r.jump.clone()))
            .child(format!("/ {n}"))
            .child(b(2, "跳转").on_click(cx.listener(move |s, _, _, cx| {
                let v = s
                    .reader
                    .as_ref()
                    .unwrap()
                    .jump
                    .read(cx)
                    .content
                    .trim()
                    .parse()
                    .unwrap_or(0);
                s.read_page(id, v, cx)
            })))
            .child(b(3, "下一页").on_click(cx.listener(move |s, _, _, cx| {
                if p < n {
                    s.read_page(id, p + 1, cx)
                }
            })))
            .children([-100., 100.].into_iter().enumerate().map(|(i, delta)| {
                b(4 + i, if i == 0 { "缩小" } else { "放大" }).on_click(cx.listener(
                    move |s, _, _, cx| {
                        let r = s.reader.as_mut().unwrap();
                        r.width = (r.width + delta).clamp(340., 1540.);
                        cx.notify()
                    },
                ))
            }));
        let mut sheet = column()
            .id(("sheet", r.generation))
            .flex_1()
            .overflow_scroll()
            .p_3();
        if let Some((image, ratio)) = &r.picture {
            sheet = sheet.child(
                div()
                    .w(px(r.width))
                    .h(px(r.width * ratio))
                    .flex_shrink_0()
                    .mx_auto()
                    .child(img(image.clone()).size_full()),
            );
        } else if self.error.is_empty() {
            sheet = sheet.child("正在渲染…")
        }
        let panel = column()
            .id("refs")
            .w(px(247.))
            .p_3()
            .flex_shrink_0()
            .bg(rgb(0xffffff))
            .gap_2()
            .overflow_y_scroll()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(card.fields[0].clone()),
            )
            .child(format!("PDF 第 {p} 页 · 点击字段关联或取消"))
            .children(labels.into_iter().flatten().enumerate().map(|(k, label)| {
                let linked = doc.links.contains(&(k, p));
                let value = card.fields[k].clone();
                column()
                    .flex_shrink_0()
                    .gap_1()
                    .child(
                        b(
                            20 + k,
                            &format!("{} {label}", if linked { "✓" } else { "＋" }),
                        )
                        .when(!linked, |d| d.bg(rgb(0xf2f5f6)))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let r = s.reader.as_mut().unwrap();
                            match s.db.as_ref().unwrap().cite(&r.doc, k, p) {
                                Ok(()) => {
                                    if linked {
                                        r.doc.links.retain(|x| *x != (k, p))
                                    } else {
                                        r.doc.links.push((k, p))
                                    }
                                    if let Some(d) = s.docs.iter_mut().find(|v| v.id == id) {
                                        d.links = r.doc.links.clone()
                                    }
                                    s.error.clear()
                                }
                                Err(e) => s.error = e.to_string(),
                            }
                            cx.notify()
                        })),
                    )
                    .when(!value.is_empty(), |d| {
                        d.child(div().text_xs().text_color(rgb(0x526677)).child(value))
                    })
            }));
        column()
            .size_full()
            .font_family("Microsoft YaHei")
            .text_sm()
            .bg(rgb(0xdde4e7))
            .text_color(rgb(0x19323b))
            .child(bar)
            .when(!self.error.is_empty(), |d| {
                d.child(
                    div()
                        .p_2()
                        .text_color(rgb(0xb03220))
                        .child(self.error.clone()),
                )
            })
            .child(div().flex().flex_1().min_h_0().child(sheet).child(panel))
    }
}
