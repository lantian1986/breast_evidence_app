use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Chapter {
    pub title: String,
    #[serde(default)]
    pub recommendations: Vec<Recommendation>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Recommendation {
    pub scenario: String,
    pub text: String,
    pub strength: String,
    pub grade: String,
    pub limits: String,
    pub studies: String,
    pub location: String,
    pub page: Option<usize>,
    pub pdf: String,
}
pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE guide_books(owner TEXT PRIMARY KEY REFERENCES trials(id), series TEXT NOT NULL,content TEXT NOT NULL);
 INSERT INTO guide_books
 SELECT t.id, min(t.id) OVER (PARTITION BY lower(trim(n.value)),lower(trim(coalesce(o.value,'')))), '[]'
 FROM trials t JOIN draft_fields n ON n.id=t.id AND n.field=0
 LEFT JOIN draft_fields o ON o.id=t.id AND o.field=2 WHERE t.guide=1;
 PRAGMA main.user_version=4;")
}
impl Card {
    pub fn count_recs(&self) -> usize {
        self.chapters.iter().map(|x| x.recommendations.len()).sum()
    }
    pub fn version(&self) -> &str {
        if self.fields[3].is_empty() {
            "未标版本"
        } else {
            &self.fields[3]
        }
    }
    pub fn next_version(&self, label: &str, changes: &str) -> Self {
        let mut c = self.clone();
        c.id.clear();
        c.saved = false;
        c.rev = 0;
        c.deleted = false;
        c.fields[3] = label.trim().into();
        c.fields[12].clear();
        c.fields[13] = changes.trim().into();
        c.fields[14] = self.version().into();
        for f in &mut c.fields[15..] {
            f.clear()
        }
        for r in c.chapters.iter_mut().flat_map(|s| &mut s.recommendations) {
            r.page = None;
            r.location.clear();
            r.pdf.clear()
        }
        c
    }
    pub fn validate_chapters(&self) -> std::result::Result<(), String> {
        let mut titles = std::collections::HashSet::new();
        for ch in &self.chapters {
            if ch.title.trim().is_empty() || !titles.insert(ch.title.trim().to_lowercase()) {
                return Err("章节名称不能为空或重复".into());
            }
            for rec in &ch.recommendations {
                if rec.text.trim().is_empty() {
                    return Err("推荐意见不能为空".into());
                }
                if rec.page == Some(0) || rec.page.is_some() != !rec.pdf.is_empty() {
                    return Err("页码与 PDF 必须同时指定".into());
                }
            }
        }
        Ok(())
    }
    pub fn load_book(&mut self, db: &Connection) -> Result<()> {
        let (series, json): (String, String) = db.query_row(
            "SELECT series,content FROM guide_books WHERE owner=?",
            [&self.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        self.series = series;
        self.chapters = serde_json::from_str(&json).map_err(|_| rusqlite::Error::InvalidQuery)?;
        self.validate_chapters()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        Ok(())
    }
    pub fn write_book(&self, db: &Connection, id: &str) -> Result<()> {
        self.validate_chapters()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        let series = if self.series.is_empty() {
            db.query_row("SELECT b.series FROM guide_books b JOIN draft_fields t ON t.id=b.owner AND t.field=0 LEFT JOIN draft_fields org ON org.id=b.owner AND org.field=2 WHERE lower(trim(t.value))=lower(trim(?)) AND lower(trim(coalesce(org.value,'')))=lower(trim(?)) LIMIT 1",params![self.fields[0],self.fields[2]],|r|r.get::<_,String>(0)).optional()?.unwrap_or_else(||id.to_string())
        } else {
            self.series.clone()
        };
        if db.query_row("SELECT EXISTS(SELECT 1 FROM guide_books b JOIN draft_fields f ON f.id=b.owner AND f.field=3 WHERE series=? AND owner<>? AND lower(trim(value))=lower(trim(?)))",params![series,id,self.fields[3]],|r|r.get::<_,bool>(0))?{return Err(rusqlite::Error::InvalidQuery)}
        let json =
            serde_json::to_string(&self.chapters).map_err(|_| rusqlite::Error::InvalidQuery)?;
        db.execute("INSERT INTO guide_books VALUES(?,?,?) ON CONFLICT(owner) DO UPDATE SET content=excluded.content",params![id,series,json])?;
        Ok(())
    }
    pub fn chapters_match(&self, needle: &str) -> bool {
        self.chapters.iter().any(|ch| {
            ch.title.to_lowercase().contains(needle)
                || ch.recommendations.iter().any(|r| {
                    [
                        &r.scenario,
                        &r.text,
                        &r.strength,
                        &r.grade,
                        &r.limits,
                        &r.studies,
                        &r.location,
                    ]
                    .iter()
                    .any(|v| v.to_lowercase().contains(needle))
                })
        })
    }
}
use rusqlite::OptionalExtension;
impl Card {
    pub fn difference(&self, other: &Self) -> String {
        let keys = |c: &Card| {
            let mut list: Vec<_> = c
                .chapters
                .iter()
                .flat_map(|ch| ch.recommendations.iter().map(|r| (&ch.title, r)))
                .map(|(t, r)| {
                    (
                        t.clone(),
                        r.scenario.clone(),
                        r.text.clone(),
                        r.strength.clone(),
                        r.grade.clone(),
                        r.limits.clone(),
                        r.studies.clone(),
                    )
                })
                .collect();
            if !c.fields[8].is_empty() {
                list.push((
                    "卡片推荐".into(),
                    c.fields[6].clone(),
                    c.fields[8].clone(),
                    c.fields[9].clone(),
                    c.fields[10].clone(),
                    c.fields[11].clone(),
                    String::new(),
                ))
            }
            list
        };
        let mut left = keys(other);
        let mut right = vec![];
        for r in keys(self) {
            if let Some(k) = left.iter().position(|x| x == &r) {
                left.remove(k);
            } else {
                right.push(r)
            }
        }
        let mut text = format!(
            "与当前打开的 {} 对照 · 仅此版 {} 条，当前版独有 {} 条（改写按两条差异列出）",
            self.version(),
            left.len(),
            right.len()
        );
        for (name, list) in [("此版", left), ("当前", right)] {
            for (ch, sc, t, s, g, l, sup) in list {
                text.push_str(&format!("\n{name} · {ch}  {sc}  {t}  {s}  {g}  {l}  {sup}"))
            }
        }
        text
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup;
    #[test]
    fn migrate_archive_and_restore() -> Fallible<()> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        let mut s = Store::open(&data)?;
        let mut old = Card {
            guide: true,
            ..Default::default()
        };
        old.fields[0] = "测试指南".into();
        old.fields[2] = "示例机构".into();
        old.fields[3] = "旧版".into();
        old.fields[8] = "仅用于迁移测试".into();
        let id = s.save(&old)?;
        let first = s.all()?.remove(0);
        s.toggle(&first, false)?;
        s.0.execute_batch("DROP TABLE guide_books; PRAGMA user_version=3;")?;
        drop(s);
        let p = backup::prepare(root.path(), &data)?;
        let s = Store::open(p.staging.path())?;
        let original = s.all()?.remove(0);
        assert!(original.saved && original.id == id && original.fields[8] == old.fields[8]);
        assert_eq!(
            Connection::open(data.join("evidence.db"))?.query_row(
                "PRAGMA user_version",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            3
        );
        drop(s);
        backup::install(root.path(), p)?;
        let mut s = Store::open(&data)?;
        let mut v = original.next_version("新版", "测试更新");
        v.chapters = vec![
            Chapter {
                title: "示例章".into(),
                recommendations: vec![
                    Recommendation {
                        text: "示例甲".into(),
                        ..Default::default()
                    },
                    Recommendation {
                        text: "示例乙".into(),
                        studies: "SOUND".into(),
                        ..Default::default()
                    },
                ],
            },
            Chapter {
                title: "第二章".into(),
                ..Default::default()
            },
        ];
        s.save(&v)?;
        assert!(s.save(&v).is_err());
        let mut all = s.all()?;
        assert_eq!(all.len(), 8);
        let mut fresh = all.remove(0);
        assert!(fresh.matches(3, "SOUND 示例乙", ""));
        assert_eq!(fresh.series, original.series);
        assert_ne!(fresh.id, id);
        assert_eq!(fresh.count_recs(), 2);
        assert!(fresh.difference(&original).contains("示例乙"));
        assert_eq!(all[0].count_recs(), 0);
        let outdated = fresh.clone();
        fresh.chapters[0].recommendations.remove(0);
        s.save(&fresh)?;
        assert!(s.save(&outdated).is_err());
        drop(s);

        backup::export(root.path(), root.path())?;
        let file = fs::read_dir(root.path())?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|v| v == "bebak"))
            .unwrap();
        let restored = backup::prepare(root.path(), &file)?;
        let views = Store::open(restored.staging.path())?.all()?;
        assert_eq!(views[0].chapters, fresh.chapters);
        assert!(views[1].saved);
        assert_eq!(views[1].fields[8], old.fields[8]);
        Ok(())
    }
    #[test]
    fn import_editions() -> Fallible<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let records = intake::scan(
            vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/guide-example.json")],
            String::new(),
            false,
        );
        assert_eq!(records.len(), 2);
        for i in &records {
            assert!(i.error.is_empty(), "{}", i.error);
            db.commit_item(i)?;
        }
        let cards = db.all()?;
        assert_eq!(cards[0].series, cards[1].series);
        assert!(cards[0].count_recs() >= 3);
        assert!(cards[1].chapters.len() >= 2);
        let mut c = cards[0].clone();
        c.chapters.push(c.chapters[0].clone());
        assert!(db.save(&c).is_err());
        let mut c = cards[0].clone();
        c.chapters[0].recommendations[0].text.clear();
        assert!(db.save(&c).is_err());
        assert_eq!(db.all()?[0].chapters, cards[0].chapters);
        Ok(())
    }
}
