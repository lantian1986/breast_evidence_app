#[path = "ai.rs"]
pub mod ai;
#[path = "biblio.rs"]
mod biblio;
use super::*;
use crate::ids::{identifiers, lookup, valid};
use serde::Deserialize;
use std::collections::BTreeMap;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    version: u32,
    records: Vec<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    #[serde(default)]
    chapters: Vec<guide::Chapter>,
    title: String,
    kind: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    pmid: String,
    #[serde(default)]
    doi: String,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    #[serde(default)]
    pdf: String,
    #[serde(default)]
    citations: BTreeMap<String, Vec<usize>>,
}
const STUDY: [&str; 18] = [
    "nct",
    "description",
    "design",
    "eligibility",
    "arms",
    "endpoint",
    "population",
    "sample",
    "baseline",
    "nodes",
    "analysis",
    "followup",
    "results",
    "source",
    "publication",
    "identifiers",
    "attachment",
    "location",
];
const GUIDE: [&str; 18] = [
    "organization",
    "version",
    "population",
    "stage",
    "question",
    "scope",
    "recommendation",
    "strength",
    "grade",
    "limits",
    "updated",
    "changes",
    "previous",
    "notes",
    "source",
    "identifiers",
    "attachment",
    "location",
];
#[derive(Clone, Default)]
pub struct Item {
    pub card: Card,
    pub origin: String,
    pub note: String,
    pub error: String,
    pub selected: bool,
    pub pdf: Option<(PathBuf, String, usize)>,
    pub links: Vec<(usize, usize)>,
    pub raw: bool,
}
impl Item {
    fn fail(label: String, e: impl ToString) -> Self {
        Self {
            origin: label,
            error: e.to_string(),
            ..Default::default()
        }
    }
    pub fn ids(&self) -> Vec<String> {
        identifiers(&self.card.fields[17], false)
    }
    pub fn enrich(&mut self) {
        if !self.error.is_empty() {
            return;
        }
        let ids = self.ids();
        if ids.is_empty() {
            return;
        }
        self.apply_metadata(&ids.iter().find_map(|id| lookup(id)))
    }
    pub fn apply_metadata(&mut self, result: &Option<crate::ids::Metadata>) {
        let ids = self.ids();
        let Some(m) = result else {
            self.note = "未找到匹配元数据或网络不可用，可重试".into();
            return;
        };
        let returned = identifiers(&m.ids, false);
        if ids.iter().any(|id| {
            returned
                .iter()
                .any(|v| v.starts_with("10.") == id.starts_with("10."))
                && !returned.contains(id)
        }) {
            self.error = "PMID 与 DOI 不一致".into();
            self.selected = false;
            return;
        }
        if self.raw {
            self.card.fields[0] = m.title.clone()
        }
        if !m.source.is_empty() && (self.raw || self.card.fields[16].is_empty()) {
            self.card.fields[16] = m.source.clone()
        }
        for id in returned {
            if !ids.contains(&id) {
                self.card.fields[17].push_str(&format!(
                    " · {} {id}",
                    if id.starts_with("10.") { "DOI" } else { "PMID" }
                ));
            }
        }
        self.note = if m.source.is_empty() {
            "已匹配题名".into()
        } else {
            m.source.clone()
        };
    }
}
fn inspect(path: &Path, extract: bool) -> Fallible<Item> {
    if fs::metadata(path)?.len() > 300 * 1024 * 1024 {
        return Err("单份 PDF 超过 300 MB".into());
    }
    let bytes = fs::read(path)?;
    let digest = hash(&bytes);
    let pages = std::panic::catch_unwind(|| parse(bytes.clone()).map(|p| p.pages().len()))
        .map_err(|_| "PDF 解析异常")??;
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let mut i = Item {
        origin: path.display().to_string(),
        raw: extract,
        selected: true,
        pdf: Some((path.to_owned(), digest, pages)),
        ..Default::default()
    };
    i.card.fields[0] = name.clone();
    if extract {
        let local = std::panic::catch_unwind(|| biblio::read(&bytes)).unwrap_or_default();
        if !local.title.is_empty() {
            i.card.fields[0] = local.title
        }
        i.card.fields[16] = crate::ids::citation(&local.author, &local.journal, &local.date, "PDF");
        let mut ids = identifiers(
            &name,
            (6..=9).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_digit()),
        );
        for id in local.ids {
            if !ids.contains(&id) {
                ids.push(id)
            }
        }
        if ids.iter().filter(|x| x.starts_with("10.")).count() > 1
            || ids.iter().filter(|x| !x.starts_with("10.")).count() > 1
        {
            i.note = "识别出多个候选，未绑定编号，请核对原文".into();
            i.selected = false;
        } else {
            i.card.fields[17] = ids
                .iter()
                .map(|s| format!("{} {s}", if s.starts_with("10.") { "DOI" } else { "PMID" }))
                .collect::<Vec<_>>()
                .join(" · ");
            i.note = if ids.is_empty() {
                "未识别编号，保留本地信息，请核对"
            } else {
                "PDF 或文件名候选，请核对"
            }
            .into()
        }
    }
    Ok(i)
}
fn record(v: serde_json::Value, path: &Path) -> Fallible<Item> {
    let r: Record = serde_json::from_value(v)?;
    let guide = match r.kind.as_str() {
        "guide" => true,
        "trial" => false,
        _ => return Err("kind 应为 trial 或 guide".into()),
    };
    if r.title.trim().is_empty() {
        return Err("缺少标题".into());
    }
    let mut i = if r.pdf.is_empty() {
        Item::default()
    } else {
        let rel = Path::new(&r.pdf);
        if !rel
            .components()
            .all(|v| matches!(v, std::path::Component::Normal(_)))
            || r.pdf.contains(':')
            || !r.pdf.to_lowercase().ends_with(".pdf")
        {
            return Err("请使用包内 PDF 相对路径".into());
        }
        let base = path.canonicalize()?.parent().unwrap().to_owned();
        let file = base.join(rel).canonicalize()?;
        if !file.starts_with(&base) {
            return Err("附件超出包目录".into());
        }
        inspect(&file, false)?
    };
    let keys = if guide { GUIDE } else { STUDY };
    let idx = |key: &str| {
        keys.iter()
            .position(|k| *k == key)
            .map(|n| n + 2)
            .ok_or_else(|| format!("未知字段 {key}"))
    };
    let f = &mut i.card.fields;
    i.card.guide = guide;
    f[0] = r.title.trim().into();
    f[1] = r.tags.join("，");
    for (k, v) in r.fields {
        f[idx(&k)?] = v.trim().into()
    }
    for (k, nums) in r.citations {
        let field = idx(&k)?;
        for p in nums {
            if p == 0 || p > i.pdf.as_ref().map_or(0, |x| x.2) {
                return Err("引用页码无效或缺少 PDF".into());
            }
            if !i.links.contains(&(field, p)) {
                i.links.push((field, p));
            }
        }
    }
    if !guide && !f[2].is_empty() {
        f[2] = f[2].to_ascii_uppercase();
        if f[2].len() != 11
            || !f[2].starts_with("NCT")
            || !f[2].as_bytes()[3..].iter().all(u8::is_ascii_digit)
        {
            return Err("登记号应为 NCT 加八位数字".into());
        }
    }
    for (key, id) in [("PMID", r.pmid), ("DOI", r.doi)] {
        if !id.is_empty() {
            if !valid(&id) || id.starts_with("10.") != (key == "DOI") {
                return Err(format!("{key} 格式错误").into());
            }
            f[17] = format!("{} {key} {id}", f[17]).trim().into();
        }
    }
    if !guide && !r.chapters.is_empty() {
        return Err("章节只适用于指南".into());
    }
    i.card.chapters = r.chapters;
    for rec in i
        .card
        .chapters
        .iter_mut()
        .flat_map(|s| &mut s.recommendations)
    {
        if !rec.pdf.is_empty() {
            return Err("请在记录顶层指定 PDF".into());
        }
        if let Some(p) = rec.page {
            let (_, digest, n) = i.pdf.as_ref().ok_or("带页码的推荐必须附 PDF")?;
            if p == 0 || p > *n {
                return Err("推荐页码超出 PDF 范围".into());
            }
            rec.pdf = digest.clone();
        }
    }
    i.card.validate_chapters()?;
    if !i.card.chapters.is_empty() {
        i.note = format!(
            "{} 章 · {} 条推荐",
            i.card.chapters.len(),
            i.card.count_recs()
        );
    }
    i.selected = true;
    Ok(i)
}
pub fn scan(paths: Vec<PathBuf>, text: String, guide: bool) -> Vec<Item> {
    let mut out = vec![];
    let mut paths = paths;
    if !text.trim().is_empty() {
        let parsed = identifiers(&text, true);
        if parsed.is_empty() {
            out.push(Item::fail(text, "未识别到 PMID 或 DOI"))
        }
        for id in parsed {
            let label = format!(
                "{} {id}",
                if id.starts_with("10.") { "DOI" } else { "PMID" }
            );
            let mut item = Item {
                origin: label.clone(),
                raw: true,
                selected: true,
                ..Default::default()
            };
            item.card.guide = guide;
            item.card.fields[0] = label.clone();
            item.card.fields[17] = label;
            out.push(item)
        }
    }
    while let Some(path) = paths.pop() {
        let label = path.display().to_string();
        if path.is_dir() {
            match fs::read_dir(&path) {
                Ok(dir) => {
                    for f in dir {
                        match f {
                            Ok(e) => {
                                let p = e.path();
                                if p.is_file() && matches!(ext(&p).as_str(), "pdf" | "json") {
                                    paths.push(p)
                                }
                            }
                            Err(e) => out.push(Item::fail(label.clone(), e)),
                        }
                    }
                }
                Err(e) => out.push(Item::fail(label, e)),
            }
            continue;
        }
        match ext(&path).as_str() {
            "pdf" => match inspect(&path, true) {
                Ok(mut i) => {
                    i.card.guide = guide;
                    out.push(i)
                }
                Err(e) => out.push(Item::fail(label, e)),
            },
            "json" => {
                let pack = (|| -> Fallible<Pack> {
                    let s = fs::read_to_string(&path)?;
                    Ok(serde_json::from_str(s.trim_start_matches('\u{feff}'))?)
                })();
                match pack {
                    Ok(pack) if pack.version == 1 && !pack.records.is_empty() => {
                        for (n, v) in pack.records.into_iter().enumerate() {
                            let src = format!("{label} #{}", n + 1);
                            match record(v, &path) {
                                Ok(mut i) => {
                                    i.origin = src;
                                    out.push(i)
                                }
                                Err(e) => out.push(Item::fail(src, e)),
                            }
                        }
                    }
                    Ok(_) => out.push(Item::fail(label, "不支持的包版本或记录为空")),
                    Err(e) => out.push(Item::fail(label, e)),
                }
            }
            _ => out.push(Item::fail(label, "仅支持 PDF 和 JSON")),
        }
    }
    out.sort_by_key(|v| v.raw);
    out
}
fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
#[derive(Debug, PartialEq)]
pub enum Plan {
    New,
    Attach(String, String),
    Skip(String),
}
pub fn plan(i: &Item, cards: &[Card], docs: &[Document]) -> Plan {
    if !i.error.is_empty() {
        return Plan::Skip(i.error.clone());
    }
    if let Some((_, hash, _)) = &i.pdf {
        if docs
            .iter()
            .any(|d| d.path.file_stem().unwrap_or_default().to_string_lossy() == *hash)
        {
            return Plan::Skip("已有相同 PDF（含归档）".into());
        }
    }
    let f = &i.card.fields;
    let ids = i.ids();
    let mut exact = vec![];
    for c in cards {
        let other = identifiers(&c.fields[17], true);
        if ids.iter().any(|s| other.contains(s)) {
            exact.push(c)
        }
    }
    if exact.len() > 1 {
        return Plan::Skip("编号关联多张卡片，请手工核对".into());
    }
    if let Some(c) = exact.first() {
        let known = identifiers(&c.fields[17], true);
        if ids.iter().any(|s| {
            !known.contains(s)
                && known
                    .iter()
                    .any(|v| v.starts_with("10.") == s.starts_with("10."))
        }) {
            return Plan::Skip("部分编号与已有关联冲突，请核对".into());
        }
        if !c.deleted && i.raw && i.pdf.is_some() && c.guide == i.card.guide {
            return Plan::Attach(c.id.clone(), c.fields[0].clone());
        }
        return Plan::Skip(format!("编号已存在：{}", c.fields[0]));
    }
    if let Some(c) = cards.iter().find(|c| {
        !c.guide && !i.card.guide && !f[2].is_empty() && f[2].eq_ignore_ascii_case(&c.fields[2])
    }) {
        return Plan::Skip(format!("同一登记号，待核对随访：{}", c.fields[0]));
    }
    if cards.iter().any(|c| {
        i.card.guide == c.guide
            && f[0].eq_ignore_ascii_case(&c.fields[0])
            && (!c.guide
                || (f[2].eq_ignore_ascii_case(&c.fields[2])
                    && f[3].eq_ignore_ascii_case(&c.fields[3])))
    }) {
        return Plan::Skip("同名记录已存在（含回收站）".into());
    }
    Plan::New
}
impl Store {
    pub fn commit_item(&mut self, i: &Item) -> Fallible<String> {
        let action = plan(i, &self.all()?, &self.documents()?);
        if let Plan::Skip(reason) = action {
            return Err(reason.into());
        }
        if let Some((file, digest, _)) = &i.pdf {
            if hash(&fs::read(file)?) != *digest {
                return Err("PDF 已变化，请重新预览".into());
            }
        }
        let tx = self.0.transaction()?;
        let id = match action {
            Plan::Attach(id, _) => id,
            _ => Store::write_card(&tx, &i.card)?,
        };
        if let Some((file, digest, _)) = &i.pdf {
            Self::write_pdf(&tx, &id, file, Some(digest))?;
            for &(k, p) in &i.links {
                tx.execute("INSERT INTO citations(doc,field,page) SELECT id,?,? FROM documents WHERE owner=? AND digest=?",params![k,p,id,digest])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }
}
pub fn preview(items: &[Item], cards: &[Card], docs: &[Document]) -> Vec<Plan> {
    let mut seen = std::collections::HashSet::new();
    items
        .iter()
        .map(|i| {
            let action = plan(i, cards, docs);
            if matches!(action, Plan::Skip(_)) {
                return action;
            }
            let mut keys = i.ids();
            if let Some((_, h, _)) = &i.pdf {
                keys.push(format!("file:{h}"))
            }
            if !i.card.guide && !i.card.fields[2].is_empty() {
                keys.push(format!("nct:{}", i.card.fields[2]))
            }
            keys.push(format!(
                "name:{}:{}:{}",
                i.card.guide,
                i.card.fields[0].to_lowercase(),
                if i.card.guide {
                    format!("{}:{}", i.card.fields[2], i.card.fields[3]).to_lowercase()
                } else {
                    String::new()
                }
            ));
            if keys.iter().any(|k| seen.contains(k)) {
                return Plan::Skip("同批重复或同一研究，请核对".into());
            }
            if i.selected {
                seen.extend(keys)
            }
            action
        })
        .collect()
}
#[test]
fn batch_and_restore() -> Fallible<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("data");
    fs::create_dir(&dir)?;
    let mut db = Store::open(&dir)?;
    let path = root.path().join("混合.json");
    fs::write(
        &path,
        r#"{"version":1,"records":[
 {"kind":"guide","title":"测试指南","fields":{"version":"测试版","organization":"测试"}},
 {"kind":"trial","title":"导入测试","tags":["测试"],"fields":{"description":"仅供测试"}},
 {"kind":"trial","title":"导入测试"},
 {"kind":"trial","title":"缺文件","pdf":"missing.pdf"},
 {"kind":"guide","title":"越界","pdf":"../test.pdf"},
 {"kind":"trial","title":"无效字段","fields":{"wrong":"x"}},
 {"kind":"trial","title":"重复","pmid":"28898379"}
 ]}"#,
    )?;
    let items = scan(vec![root.path().to_owned()], String::new(), false);
    assert_eq!(items.len(), 7);
    let actions = preview(&items, &db.all()?, &db.documents()?);
    assert_eq!(actions.iter().filter(|v| matches!(v, Plan::New)).count(), 2);
    assert_eq!(db.all()?.len(), 6);
    for (a, i) in actions.iter().zip(&items) {
        if matches!(a, Plan::New) {
            db.commit_item(i)?;
            assert!(db.commit_item(i).is_err());
        }
    }
    assert_eq!(db.all()?.len(), 8);
    let restored = crate::backup::prepare(root.path(), &dir)?;
    assert_eq!(Store::open(restored.staging.path())?.all()?.len(), 8);
    Ok(())
}
