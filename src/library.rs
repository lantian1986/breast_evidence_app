#[path = "guide.rs"]
pub mod guide;
#[path = "import.rs"]
pub mod intake;
pub const NAMES: [&str; 6] = [
    "ACOSOG Z0011",
    "AMAROS",
    "SENOMAC",
    "POSNOC",
    "SOUND",
    "INSEMA",
];
pub const TOPICS: [&str; 6] = [
    "长期随访",
    "治疗方案",
    "入组与基线",
    "研究更新",
    "患者筛选",
    "非劣效设计",
];
use rusqlite::{Connection, Result, params};
use std::path::Path;
pub type Fields = [String; 20];
#[derive(Clone, Default)]
pub struct Card {
    pub id: String,
    pub fields: Fields,
    pub demo: bool,
    pub sources: Vec<(usize, String, String, String)>,
    pub guide: bool,
    pub series: String,
    pub chapters: Vec<guide::Chapter>,
    pub saved: bool,
    pub deleted: bool,
    pub rev: i64,
}
impl Card {
    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.fields[1]
            .split([',', '，', '、', ';', '；'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    pub fn matches(&self, scope: usize, q: &str, tag: &str) -> bool {
        (scope == 1 || scope == 2 || self.guide == (scope == 3))
            && self.deleted == (scope == 2)
            && (scope != 1 || self.saved)
            && (tag.is_empty() || self.tags().any(|t| t == tag))
            && q.split_whitespace().all(|word| {
                (self.guide && self.chapters_match(&word.to_lowercase()))
                    || self
                        .fields
                        .iter()
                        .any(|v| v.to_lowercase().contains(&word.to_lowercase()))
            })
    }
}
pub struct Store(Connection);
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut db = Connection::open(dir.join("evidence.db"))?;
        db.execute(
            "ATTACH DATABASE ? AS personal",
            [dir.join("personal.db").to_string_lossy().as_ref()],
        )?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA busy_timeout=1500;")?;
        let tx = db.transaction()?;
        let ver: i64 = tx.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
        let pv: i64 = tx.query_row("PRAGMA personal.user_version", [], |r| r.get(0))?;
        if ver > 4 || pv > 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if pv == 0 {
            tx.execute_batch("CREATE TABLE personal.favorites(id TEXT PRIMARY KEY); PRAGMA personal.user_version=1;")?;
        }
        if ver == 0 {
            tx.execute_batch("CREATE TABLE trials(id TEXT PRIMARY KEY, demo INTEGER NOT NULL, deleted INTEGER DEFAULT 0, rev INTEGER DEFAULT 1);
 CREATE TABLE draft_fields(id TEXT REFERENCES trials(id), field INTEGER CHECK(field BETWEEN 0 AND 19), value TEXT NOT NULL,PRIMARY KEY(id,field));
 PRAGMA main.user_version=1;")?;
            for (i, name) in NAMES.iter().enumerate() {
                let id = format!("demo-{i}");
                tx.execute("INSERT INTO trials(id,demo) VALUES (?,1)", [&id])?;
                for (k, v) in [(0, *name), (1, "局部治疗，腋窝管理"), (3, TOPICS[i])] {
                    tx.execute("INSERT INTO draft_fields VALUES(?,?,?)", params![id, k, v])?;
                }
            }
        }
        if ver < 2 {
            tx.execute_batch("ALTER TABLE trials ADD COLUMN guide INTEGER NOT NULL DEFAULT 0;
 CREATE TABLE documents(id INTEGER PRIMARY KEY, owner TEXT NOT NULL REFERENCES trials(id), digest TEXT NOT NULL, name TEXT NOT NULL, pages INTEGER NOT NULL, hidden INTEGER DEFAULT 0, UNIQUE(owner,digest));
 CREATE TABLE citations(doc INTEGER REFERENCES documents(id),field INTEGER CHECK(field BETWEEN 0 AND 19),page INTEGER CHECK(page>=1),PRIMARY KEY(doc,field,page));
 PRAGMA main.user_version=2;")?;
        }
        if ver < 3 {
            seed(&tx)?;
        }
        if ver < 4 {
            guide::migrate(&tx)?;
        }
        tx.commit()?;
        Ok(Self(db))
    }
    pub fn all(&self) -> Result<Vec<Card>> {
        let mut stmt=self.0.prepare("SELECT t.id,demo,deleted,rev,f.id IS NOT NULL,d.field,d.value,t.guide FROM trials t LEFT JOIN personal.favorites f ON f.id=t.id JOIN draft_fields d ON t.id=d.id ORDER BY demo,t.rowid DESC,d.field")?;
        let mut rows = stmt.query([])?;
        let mut out: Vec<Card> = vec![];
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            if out.last().is_none_or(|c| c.id != id) {
                out.push(Card {
                    id,
                    demo: r.get(1)?,
                    guide: r.get(7)?,
                    deleted: r.get(2)?,
                    rev: r.get(3)?,
                    saved: r.get(4)?,
                    ..Default::default()
                });
            }
            *out.last_mut()
                .unwrap()
                .fields
                .get_mut(r.get::<_, usize>(5)?)
                .ok_or(rusqlite::Error::InvalidQuery)? = r.get(6)?;
        }
        for c in &mut out {
            if c.guide {
                c.load_book(&self.0)?;
            }
            let mut refs=self.0.prepare("SELECT s.field,s.value,f.title,f.url FROM source_fields s JOIN field_sources f USING(trial,field) WHERE trial=? ORDER BY f.rowid")?;
            c.sources = refs
                .query_map([&c.id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<Result<_>>()?;
        }
        Ok(out)
    }
    pub fn save(&mut self, c: &Card) -> Result<String> {
        if c.fields[0].trim().is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let tx = self.0.transaction()?;
        let id = Self::write_card(&tx, c)?;
        tx.commit()?;
        Ok(id)
    }
    fn write_card(tx: &Connection, c: &Card) -> Result<String> {
        let id = if c.id.is_empty() {
            tx.query_row(
                "INSERT INTO trials(id,demo,guide) VALUES(lower(hex(randomblob(16))),0,?) RETURNING id",
                [c.guide],
                |r| r.get::<_, String>(0),
            )?
        } else {
            if tx.execute(
                "UPDATE trials SET rev=rev+1 WHERE id=? AND rev=? AND deleted=0",
                params![c.id, c.rev],
            )? != 1
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            c.id.clone()
        };
        for (k, v) in c.fields.iter().enumerate() {
            tx.execute(
                "INSERT OR REPLACE INTO draft_fields VALUES(?,?,?)",
                params![id, k, v.trim()],
            )?;
        }
        if c.guide {
            c.write_book(tx, &id)?;
        }
        Ok(id)
    }
    pub fn toggle(&self, c: &Card, trash: bool) -> Result<()> {
        let n = if trash {
            self.0.execute(
                "UPDATE trials SET deleted=1-deleted,rev=rev+1 WHERE id=? AND rev=?",
                params![c.id, c.rev],
            )?
        } else if c.saved {
            self.0
                .execute("DELETE FROM personal.favorites WHERE id=?", [&c.id])?
        } else {
            self.0
                .execute("INSERT INTO personal.favorites VALUES(?)", [&c.id])?
        };
        if n != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }
}
#[test]
fn lifecycle() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "be-test-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut s = Store::open(&dir)?;
    assert_eq!(s.all()?.len(), 6);
    let mut c = Card::default();
    assert!(s.save(&c).is_err());
    c.fields[0] = "Trial A".into();
    c.fields[1] = "腋窝，放疗".into();
    c.fields[2] = "NCT123".into();
    let id = s.save(&c)?;
    let mut c = s.all()?.remove(0);
    assert_eq!(c.id, id);
    c.fields[19] = "表 2".into();
    s.save(&c)?;
    assert!(s.save(&c).is_err());
    s.toggle(&c, false)?;
    drop(s);
    let s = Store::open(&dir)?;
    let c = s.all()?.remove(0);
    assert!(c.matches(1, "trial nct123 表", "放疗"));
    assert!(!c.matches(0, "", "化疗"));
    s.toggle(&c, true)?;
    drop(s);
    let s = Store::open(&dir)?;
    let c = s.all()?.remove(0);
    assert!(c.matches(2, "", ""));
    assert!(!c.matches(1, "", ""));
    s.toggle(&c, true)?;
    assert!(s.all()?[0].matches(1, "", ""));
    assert_eq!(s.all()?.len(), 7);
    drop(s);
    for file in ["personal.db", "evidence.db"] {
        std::fs::remove_file(dir.join(file)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
    Ok(())
}
use hayro::hayro_syntax::Pdf;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
#[derive(Clone)]
pub struct Document {
    pub id: i64,
    pub owner: String,
    pub name: String,
    pub path: PathBuf,
    pub pages: usize,
    pub hidden: bool,
    pub links: Vec<(usize, usize)>,
}
pub type Fallible<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn parse(data: Vec<u8>) -> Fallible<Pdf> {
    let pdf = Pdf::new(data).map_err(|_| "无法解析 PDF，请检查文件是否损坏或加密")?;
    if pdf.pages().is_empty() {
        return Err("PDF 没有页面".into());
    }
    Ok(pdf)
}
impl Store {
    fn folder(&self) -> PathBuf {
        Path::new(self.0.path().unwrap())
            .parent()
            .unwrap()
            .join("papers")
    }
    pub fn import(&self, owner: &str, path: &Path) -> Fallible<()> {
        Self::write_pdf(&self.0, owner, path, None)
    }
    fn write_pdf(
        db: &Connection,
        owner: &str,
        path: &Path,
        expected: Option<&str>,
    ) -> Fallible<()> {
        let data = fs::read(path)?;
        let digest = hash(&data);
        let count = std::panic::catch_unwind(|| parse(data.clone()).map(|p| p.pages().len()))
            .map_err(|_| "无法读取 PDF")??;
        if expected.is_some_and(|h| h != digest) {
            return Err("PDF 内容已变化".into());
        }
        let folder = Path::new(db.path().unwrap())
            .parent()
            .unwrap()
            .join("papers");
        fs::create_dir_all(&folder)?;
        let dest = folder.join(format!("{digest}.pdf"));
        if !dest.exists() {
            use std::io::Write;
            let tmp = folder.join(format!("{digest}.{}.tmp", std::process::id()));
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&data)?;
            f.sync_all()?;
            drop(f);
            fs::rename(tmp, &dest)?;
        } else if hash(&fs::read(&dest)?) != digest {
            return Err("已有附件校验失败".into());
        }
        db.execute("INSERT INTO documents(owner,digest,name,pages) VALUES(?,?,?,?) ON CONFLICT(owner,digest) DO UPDATE SET hidden=0",params![owner,digest,path.file_name().unwrap().to_string_lossy(),count])?;
        Ok(())
    }
    pub fn documents(&self) -> Result<Vec<Document>> {
        let mut stmt = self
            .0
            .prepare("SELECT id,owner,name,digest,pages,hidden FROM documents ORDER BY id DESC")?;
        let mut docs = vec![];
        let mut refs = self
            .0
            .prepare("SELECT field,page FROM citations WHERE doc=? ORDER BY field,page")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let digest: String = r.get(3)?;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            docs.push(Document {
                id,
                owner: r.get(1)?,
                name: r.get(2)?,
                path: self.folder().join(format!("{digest}.pdf")),
                pages: r.get(4)?,
                hidden: r.get(5)?,
                links: refs
                    .query_map([id], |q| Ok((q.get(0)?, q.get(1)?)))?
                    .collect::<Result<_>>()?,
            });
        }
        Ok(docs)
    }
    pub fn hide(&self, id: i64) -> Result<()> {
        self.0
            .execute("UPDATE documents SET hidden=1-hidden WHERE id=?", [id])?;
        Ok(())
    }
    pub fn cite(&self, d: &Document, k: usize, p: usize) -> Result<()> {
        if !(1..=d.pages).contains(&p) || k >= 20 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let sql = if d.links.contains(&(k, p)) {
            "DELETE FROM citations WHERE doc=? AND field=? AND page=?"
        } else {
            "INSERT INTO citations VALUES(?,?,?)"
        };
        self.0.execute(sql, params![d.id, k, p])?;
        Ok(())
    }
}
pub fn raster(path: &Path, page: usize) -> std::result::Result<image::RgbaImage, String> {
    std::panic::catch_unwind(|| -> Fallible<image::RgbaImage> {
        let data = fs::read(path)?;
        if path.file_stem().unwrap().to_string_lossy() != hash(&data) {
            return Err("文件校验失败".into());
        }
        let pdf = parse(data)?;
        let p = pdf.pages().iter().nth(page - 1).ok_or("页码越界")?;
        let (w, h) = p.render_dimensions();
        if !w.is_finite() || !h.is_finite() || w < 1. || h < 1. {
            return Err("页面尺寸异常".into());
        }
        let scale = (1550. / w).min(2400. / h);
        let pix = hayro::render(
            p,
            &hayro::RenderCache::new(),
            &Default::default(),
            &Default::default(),
            &hayro::PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
            },
        );
        let mut data = pix.data_as_u8_slice().to_vec();
        for pixel in data.chunks_exact_mut(4) {
            pixel.swap(0, 2)
        }
        Ok(
            image::RgbaImage::from_raw(pix.width() as u32, pix.height() as u32, data)
                .ok_or("无法转换页面")?,
        )
    })
    .map_err(|_| "PDF 页面渲染失败".to_string())?
    .map_err(|e| e.to_string())
}
#[test]
fn pdf_and_guideline() -> Fallible<()> {
    use std::fmt::Write;
    let dir = std::env::temp_dir().join(format!(
        "be-pdf-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    let mut db = Store::open(&dir)?;
    let mut g = Card {
        guide: true,
        ..Default::default()
    };
    g.fields[0] = "指南测试".into();
    g.fields[2] = "机构".into();
    g.fields[8] = "示例".into();
    let owner = db.save(&g)?;
    assert!(db.all()?[0].matches(3, "机构", ""));
    assert!(!db.all()?[0].matches(0, "", ""));
    let path = dir.join("样本.pdf");
    fs::write(&path, b"invalid")?;
    assert!(db.import(&owner, &path).is_err());
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = vec![];
    for obj in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 6 0 R >>",
        "<< /Length 16 >>\nstream\n0 0 100 100 re f\nendstream",
        "<< /Length 0 >>\nstream\n\nendstream",
    ] {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{obj}\nendobj", offsets.len())?;
    }
    let start = pdf.len();
    pdf.push_str("xref\n0 7\n0000000000 65535 f \n");
    for pos in offsets {
        writeln!(pdf, "{pos:010} 00000 n ")?;
    }
    writeln!(
        pdf,
        "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
    )?;
    fs::write(&path, pdf)?;
    let pack = tempfile::tempdir()?;
    let f = pack.path().join("PMID 28898379.pdf");
    fs::copy(&path, &f)?;
    let raw = intake::scan(vec![f.clone()], String::new(), false);
    assert_eq!(raw[0].ids(), ["28898379"]);
    let mut dest = Store::open(pack.path())?;
    assert!(matches!(
        intake::plan(&raw[0], &dest.all()?, &[]),
        intake::Plan::Attach(_, _)
    ));
    let j = pack.path().join("关联.json");
    fs::write(
        &j,
        r#"{"version":1,"records":[{"kind":"guide","title":"测试引用","chapters":[{"title":"测试章节","recommendations":[{"text":"示例","page":2}]}],"pdf":"PMID 28898379.pdf","citations":{"recommendation":[2]}},{"kind":"trial","title":"错误","pdf":"PMID 28898379.pdf","citations":{"results":[3]}}]}"#,
    )?;
    let input = intake::scan(vec![j], String::new(), false);
    assert!(!input[1].error.is_empty());
    fs::write(&f, b"changed")?;
    assert!(dest.commit_item(&input[0]).is_err());
    assert_eq!(dest.all()?.len(), 6);
    fs::copy(&path, &f)?;
    dest.commit_item(&input[0])?;
    assert_eq!(dest.documents()?[0].links, vec![(8, 2)]);
    let item = dest.all()?.remove(0);
    assert_eq!(item.chapters[0].recommendations[0].page, Some(2));
    let fork = item.next_version("新版", "");
    assert_eq!(fork.chapters[0].recommendations[0].page, None);
    let tmpfile_dir = tempfile::tempdir()?;
    let staged = crate::backup::prepare(tmpfile_dir.path(), pack.path())?;
    assert_eq!(
        Store::open(staged.staging.path())?.all()?[0].chapters,
        item.chapters
    );
    assert!(dest.commit_item(&raw[0]).is_err());
    db.import(&owner, &path)?;
    db.import(&owner, &path)?;
    db.import("demo-0", &path)?;
    assert_eq!(db.documents()?.len(), 2);
    let d = db
        .documents()?
        .into_iter()
        .find(|d| d.owner == owner)
        .unwrap();
    assert_eq!(d.pages, 2);
    assert_eq!(fs::read_dir(db.folder())?.count(), 1);
    assert_eq!(raster(&d.path, 1)?.get_pixel(100, 100)[0], 0);
    assert_eq!(raster(&d.path, 2)?.get_pixel(100, 100)[0], 255);
    assert!(db.cite(&d, 8, 3).is_err());
    db.cite(&d, 8, 2)?;
    db.hide(d.id)?;
    drop(db);
    let db = Store::open(&dir)?;
    let d = db
        .documents()?
        .into_iter()
        .find(|d| d.owner == owner)
        .unwrap();
    assert!(d.hidden);
    assert_eq!(d.links, vec![(8, 2)]);
    let tmp = tempfile::tempdir()?;
    let p = crate::backup::prepare(tmp.path(), &dir)?;
    crate::backup::recover(tmp.path())?;
    crate::backup::install(tmp.path(), p)?;
    let output = tmp.path().join("导出位置");
    fs::create_dir(&output)?;
    crate::backup::export(tmp.path(), &output)?;
    let file = fs::read_dir(&output)?.next().unwrap()?.path();
    let p = crate::backup::prepare(tmp.path(), &file)?;
    let migrated = Store::open(p.staging.path())?;
    let linked = migrated
        .documents()?
        .into_iter()
        .find(|doc| doc.owner == owner)
        .unwrap();
    assert!(linked.hidden && linked.links == vec![(8, 2)]);
    assert_eq!(raster(&linked.path, 2)?.get_pixel(100, 100)[0], 255);
    drop(migrated);
    drop(p);
    let original = fs::read(&d.path)?;
    fs::write(&d.path, b"broken")?;
    assert!(crate::backup::prepare(tmp.path(), &dir).is_err());
    fs::remove_file(&d.path)?;
    assert!(crate::backup::prepare(tmp.path(), &dir).is_err());
    fs::write(&d.path, original)?;
    db.hide(d.id)?;
    db.cite(&d, 8, 2)?;
    assert!(
        db.documents()?
            .iter()
            .all(|d| !d.hidden && d.links.is_empty())
    );
    drop(db);
    fs::remove_file(d.path)?;
    fs::remove_dir(dir.join("papers"))?;
    fs::remove_file(path)?;
    for f in ["personal.db", "evidence.db"] {
        fs::remove_file(dir.join(f))?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}
const AXILLA: &str = include_str!("../evidence/axilla.tsv");
fn seed(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    tx.execute_batch("CREATE TABLE source_fields(trial TEXT REFERENCES trials(id), field INTEGER,value TEXT,PRIMARY KEY(trial,field));
 CREATE TABLE field_sources(trial TEXT,field INTEGER,title TEXT,url TEXT,PRIMARY KEY(trial,field,url),FOREIGN KEY(trial,field) REFERENCES source_fields(trial,field));")?;
    for (i, name) in NAMES.iter().enumerate() {
        let id = format!("demo-{i}");
        let original:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM trials WHERE id=? AND demo=1 AND guide=0 AND rev=1 AND deleted=0 AND (SELECT value FROM draft_fields WHERE id=? AND field=0)=?)",params![id,id,name],|r|r.get(0))?;
        if !original {
            continue;
        }
        for row in AXILLA.lines() {
            let items: Vec<_> = row.split('\t').collect();
            if items[0] != i.to_string() {
                continue;
            }
            let k = items[1].parse::<usize>().unwrap();
            tx.execute(
                "INSERT INTO source_fields VALUES(?,?,?)",
                params![id, k, items[2]],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO draft_fields VALUES(?,?,?)",
                params![id, k, items[2]],
            )?;
            for pair in items[3..].chunks_exact(2) {
                tx.execute(
                    "INSERT INTO field_sources VALUES(?,?,?,?)",
                    params![id, k, pair[0], pair[1]],
                )?;
            }
        }
        tx.execute("UPDATE trials SET demo=0,rev=rev+1 WHERE id=?", [id])?;
    }
    tx.execute_batch("PRAGMA user_version=3;")?;
    Ok(())
}
impl Card {
    pub fn checked(&self) -> bool {
        !self.sources.is_empty()
            && self
                .sources
                .iter()
                .all(|(k, val, _, _)| self.fields[*k] == *val)
    }
}
#[test]
fn source_tracking() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("ATTACH ':memory:' AS personal;CREATE TABLE personal.favorites(id TEXT);CREATE TABLE trials(id TEXT PRIMARY KEY,demo INTEGER,guide INTEGER,deleted INTEGER,rev INTEGER); CREATE TABLE draft_fields(id TEXT,field INTEGER,value TEXT,PRIMARY KEY(id,field));")?;
    for (i, name) in NAMES.iter().enumerate() {
        let id = format!("demo-{i}");
        db.execute("INSERT INTO trials VALUES(?,1,0,0,1)", [&id])?;
        db.execute("INSERT INTO draft_fields VALUES(?,0,?)", params![id, name])?;
    }
    let tx = db.transaction()?;
    seed(&tx)?;
    tx.commit()?;
    let mut store = Store(db);
    let mut cards = store.all()?;
    assert_eq!(cards.len(), 6);
    for card in &cards {
        assert!(card.checked() && !card.demo);
        assert!(card.fields[2].starts_with("NCT"));
        for k in 0..20 {
            if k != 1 && k != 18 {
                assert!(
                    card.sources
                        .iter()
                        .any(|(idx, _, _, url)| *idx == k && url.starts_with("https://"))
                );
            }
        }
    }
    cards[0].fields[14] = "modified".into();
    store.save(&cards[0])?;
    assert!(!store.all()?[0].checked());
    Ok(())
}
