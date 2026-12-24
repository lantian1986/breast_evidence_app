//! Portable backups contain only the two SQLite snapshots and managed PDFs.
use crate::library::{Fallible, Store};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
const DBS: [&str; 2] = ["evidence.db", "personal.db"];
const INDEX: &str = "BreastEvidence-v1.sha256";
pub fn root() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned()
}
pub fn lock(base: &Path) -> Fallible<File> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(base.join(".instance.lock"))?;
    f.try_lock()
        .map_err(|_| "此目录已有实例在运行，请先关闭原窗口。")?;
    Ok(f)
}
pub fn recover(base: &Path) -> Fallible<()> {
    let data = base.join("data");
    let old = base.join(".rollback");
    if old.exists() {
        if data.exists() {
            archive(base)?;
        } else {
            fs::rename(old, &data)?;
        }
    }
    fs::create_dir_all(data)?;
    Ok(())
}
fn archive(base: &Path) -> Fallible<PathBuf> {
    let backups = base.join("backups");
    fs::create_dir_all(&backups)?;
    let path = tempfile::Builder::new()
        .prefix("before-restore-")
        .tempdir_in(backups)?
        .keep()
        .join("data");
    fs::rename(base.join(".rollback"), &path)?;
    Ok(path)
}
fn file_ok(path: &Path) -> Fallible<()> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(format!("不是普通文件：{}", path.display()).into());
    }
    Ok(())
}
fn safe(name: &str) -> bool {
    DBS.contains(&name)
        || name
            .strip_prefix("papers/")
            .and_then(|s| s.strip_suffix(".pdf"))
            .is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
}
fn digest(path: &Path) -> Fallible<String> {
    file_ok(path)?;
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}
fn inventory(dir: &Path) -> Fallible<BTreeMap<String, String>> {
    let mut names = vec![DBS[0].to_owned(), DBS[1].to_owned()];
    let papers = dir.join("papers");
    if papers.exists() {
        if fs::symlink_metadata(&papers)?.is_symlink() {
            return Err("附件目录不能是符号链接".into());
        }
        for e in fs::read_dir(papers)? {
            let name = format!("papers/{}", e?.file_name().to_string_lossy());
            if !safe(&name) {
                return Err(format!("未识别的附件，已停止备份：{name}").into());
            }
            names.push(name);
        }
    }
    let mut out = BTreeMap::new();
    for n in names {
        let h = digest(&dir.join(&n))?;
        if n.starts_with("papers/") && n != format!("papers/{h}.pdf") {
            return Err(format!("附件校验失败：{n}").into());
        }
        out.insert(n, h);
    }
    Ok(out)
}
fn check(dir: &Path) -> Fallible<String> {
    for (i, name) in DBS.iter().enumerate() {
        let path = dir.join(name);
        file_ok(&path)?;
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let v: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if !(1..=[4, 1][i]).contains(&v) {
            return Err(format!("{name} 数据版本不兼容：{v}").into());
        }
        if db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? != "ok"
            || db.prepare("PRAGMA foreign_key_check")?.exists([])?
        {
            return Err(format!("{name} 完整性检查失败").into());
        }
    }
    let db = Store::open(dir)?;
    let cards = db.all()?;
    let docs = db.documents()?;
    for c in &cards {
        for r in c.chapters.iter().flat_map(|ch| &ch.recommendations) {
            if let Some(p) = r.page {
                if !docs.iter().any(|d| {
                    d.owner == c.id
                        && d.path.file_stem().unwrap_or_default().to_string_lossy() == r.pdf
                        && p <= d.pages
                }) {
                    return Err("指南推荐与附件页码不匹配".into());
                }
            }
        }
    }
    for doc in &docs {
        if !doc.path.is_file()
            || doc.pages == 0
            || doc
                .links
                .iter()
                .any(|&(k, p)| k >= 20 || p == 0 || p > doc.pages)
        {
            return Err(format!("附件缺失或页码异常：{}", doc.name).into());
        }
    }
    let conn = Connection::open(dir.join(DBS[0]))?;
    let damaged:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM trials t WHERE NOT EXISTS(SELECT 1 FROM draft_fields f WHERE f.id=t.id AND field=0 AND length(trim(value))>0))",[],|r|r.get(0))?;
    if damaged {
        return Err("存在缺失名称的卡片".into());
    }
    conn.execute(
        "ATTACH DATABASE ? AS personal",
        [dir.join("personal.db").to_str().ok_or("路径编码不支持")?],
    )?;
    if conn.query_row("SELECT EXISTS(SELECT 1 FROM personal.favorites f LEFT JOIN trials t ON t.id=f.id WHERE t.id IS NULL)",[],|r|r.get::<_,bool>(0))?{
 return Err("收藏指向不存在的研究，请确认两个数据库属于同一份资料".into())
 }
    let count = |g| cards.iter().filter(|c| !c.deleted && c.guide == g).count();
    Ok(format!(
        "研究 {} · 指南 {} · 收藏 {} · 回收站 {} · 附件记录 {}",
        count(false),
        count(true),
        cards.iter().filter(|c| c.saved && !c.deleted).count(),
        cards.iter().filter(|c| c.deleted).count(),
        docs.len()
    ))
}
pub struct Prepared {
    manifest: BTreeMap<String, String>,
    pub staging: TempDir,
    pub summary: String,
}
pub fn prepare(base: &Path, source: &Path) -> Fallible<Prepared> {
    let staging = tempfile::Builder::new()
        .prefix(".restore-")
        .tempdir_in(base)?;
    let dir = staging.path();
    fs::create_dir(dir.join("papers"))?;
    if source.is_dir() {
        for name in DBS {
            file_ok(&source.join(name))?;
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
        let mut db = Connection::open_with_flags(source.join(DBS[0]), flags)?;
        db.execute(
            "ATTACH DATABASE ? AS personal",
            [source.join(DBS[1]).to_str().ok_or("目录编码无效")?],
        )?;
        let tx = db.transaction()?;
        tx.query_row("SELECT (SELECT count(*) FROM main.sqlite_schema),(SELECT count(*) FROM personal.sqlite_schema)",[],|_|Ok(()))?;
        tx.backup("main", dir.join(DBS[0]), None)?;
        tx.backup("personal", dir.join(DBS[1]), None)?;
        tx.commit()?;
        let papers = source.join("papers");
        if papers.exists() {
            if fs::symlink_metadata(&papers)?.is_symlink() {
                return Err("不支持链接目录".into());
            }
            for e in fs::read_dir(papers)? {
                let e = e?;
                let name = format!("papers/{}", e.file_name().to_string_lossy());
                if !safe(&name) {
                    return Err(format!("发现非托管文件：{name}").into());
                }
                file_ok(&e.path())?;
                fs::copy(e.path(), dir.join(name))?;
            }
        }
        inventory(dir)?;
    } else {
        let mut zip = ZipArchive::new(File::open(source)?)?;
        let mut index = String::new();
        zip.by_name(INDEX)?
            .take(8 * 1024 * 1024)
            .read_to_string(&mut index)?;
        let mut expected = BTreeMap::new();
        for l in index.lines() {
            let (h, n) = l.split_once("  ").ok_or("无效的清单")?;
            if !safe(n) || expected.insert(n.to_owned(), h.to_owned()).is_some() {
                return Err("清单文件名异常".into());
            }
        }
        if zip.len() != expected.len() + 1 || !DBS.iter().all(|k| expected.contains_key(*k)) {
            return Err("备份清单不完整".into());
        }
        for n in expected.keys() {
            let mut entry = zip.by_name(n)?;
            if entry.compression() != CompressionMethod::Stored || entry.is_dir() {
                return Err("不支持此备份格式".into());
            }
            let mut f = File::create_new(dir.join(n))?;
            io::copy(&mut entry, &mut f)?;
            f.sync_all()?;
        }
        if inventory(dir)? != expected {
            return Err("备份内容与 SHA-256 清单不一致".into());
        }
    }
    let summary = check(dir)?;
    Ok(Prepared {
        manifest: inventory(staging.path())?,
        staging,
        summary,
    })
}
pub fn export(base: &Path, folder: &Path) -> Fallible<String> {
    if folder
        .canonicalize()?
        .starts_with(base.join("data").canonicalize()?)
    {
        return Err("请将备份保存在 data 目录之外".into());
    }
    let state = prepare(base, &base.join("data"))?;
    let dir = state.staging.path();
    let mut temp = NamedTempFile::new_in(folder)?;
    let mut writer = ZipWriter::new(temp.as_file_mut());
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    let mut index = String::new();
    for (name, h) in state.manifest.clone() {
        writer.start_file(&name, opts)?;
        io::copy(&mut File::open(dir.join(&name))?, &mut writer)?;
        index.push_str(&format!("{h}  {name}\n"));
    }
    writer.start_file(INDEX, opts)?;
    writer.write_all(index.as_bytes())?;
    writer.finish()?.sync_all()?;
    let summary = state.summary.clone();
    drop(state);
    drop(prepare(base, temp.path())?);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let target = folder.join(format!("BreastEvidence-{stamp}.bebak"));
    temp.persist_noclobber(&target)?;
    Ok(format!(
        "备份已写入并回读校验通过。{summary}\n{}",
        target.display()
    ))
}
pub fn install(base: &Path, p: Prepared) -> Fallible<PathBuf> {
    let data = base.join("data");
    let old = base.join(".rollback");
    if old.exists() {
        return Err("存在未处理的回退目录，请重新启动".into());
    }
    if inventory(p.staging.path())? != p.manifest {
        return Err("预览后临时文件已改变，请重新选择".into());
    }
    fs::rename(&data, &old)?;
    if let Err(e) = fs::rename(p.staging.path(), &data) {
        fs::rename(&old, &data)?;
        return Err(e.into());
    }
    Ok(archive(base).unwrap_or(old))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Card;
    #[test]
    fn transfer_and_reverse() -> Fallible<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("换机 目标");
        fs::create_dir(&root)?;
        let source = tmp.path().join("原库");
        fs::create_dir(&source)?;
        let mut db = Store::open(&source)?;
        let mut c = Card {
            guide: true,
            ..Default::default()
        };
        c.fields[0] = "测试指南".into();
        db.save(&c)?;
        db.toggle(&db.all()?[0], false)?;
        recover(&root)?;
        let live = root.join("data");
        drop(Store::open(&live)?);
        let original = install(&root, prepare(&root, &source)?)?;
        let snap = Store::open(&live)?;
        assert!(snap.all()?[0].saved);
        export(&root, tmp.path())?;
        let path = fs::read_dir(tmp.path())?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "bebak"))
            .unwrap();
        drop(snap);
        install(&root, prepare(&root, &original)?)?;
        assert_eq!(Store::open(&live)?.all()?.len(), 6);
        let restored = install(&root, prepare(&root, &path)?)?;
        assert_eq!(Store::open(&restored)?.all()?.len(), 6);
        let all = Store::open(&live)?.all()?;
        assert!(all[0].saved && all[0].guide && all[0].fields[0] == "测试指南");
        assert_eq!(db.all()?.len(), 7);
        let mut buf = fs::read(&path)?;
        buf.truncate(buf.len() / 2);
        fs::write(&path, buf)?;
        assert!(prepare(&root, &path).is_err());
        assert_eq!(Store::open(&live)?.all()?.len(), 7);
        Ok(())
    }
    #[test]
    fn interrupted_and_invalid() -> Fallible<()> {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path();
        recover(base)?;
        let live = base.join("data");
        drop(Store::open(&live)?);
        fs::rename(&live, base.join(".rollback"))?;
        recover(base)?;
        assert_eq!(Store::open(&live)?.all()?.len(), 6);
        let guard = lock(base)?;
        assert!(lock(base).is_err());
        drop(guard);
        let changed = prepare(base, &live)?;
        fs::write(changed.staging.path().join("personal.db"), b"bad")?;
        assert!(install(base, changed).is_err());
        let p = prepare(base, &live)?;
        fs::rename(p.staging.path(), base.join("moved"))?;
        assert!(install(base, p).is_err());
        assert_eq!(Store::open(&live)?.all()?.len(), 6);
        let f = live.join("personal.db");
        let conn = Connection::open(&f)?;
        conn.execute_batch("PRAGMA user_version=99;")?;
        drop(conn);
        assert!(prepare(base, &live).is_err());
        fs::write(&f, b"bad")?;
        assert!(prepare(base, &live).is_err());
        for path in [
            "../evidence.db",
            "/personal.db",
            "papers/../../file.pdf",
            "C:/file.db",
            "config/key",
        ] {
            assert!(!safe(path))
        }
        Ok(())
    }
    #[test]
    fn old_schema_upgrade_preserves_source() -> Fallible<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("old");
        fs::create_dir(&source)?;
        let c = Connection::open(source.join(DBS[0]))?;
        c.execute_batch("CREATE TABLE trials(id TEXT PRIMARY KEY,demo INTEGER,deleted INTEGER,rev INTEGER);
 CREATE TABLE draft_fields(id TEXT,field INTEGER,value TEXT,PRIMARY KEY(id,field));
 INSERT INTO trials VALUES('custom',0,0,1);INSERT INTO draft_fields VALUES('custom',0,'个人研究');PRAGMA user_version=1;")?;
        let personal = Connection::open(source.join(DBS[1]))?;
        personal.execute_batch("CREATE TABLE favorites(id TEXT PRIMARY KEY); INSERT INTO favorites VALUES('custom');PRAGMA user_version=1;")?;
        let p = prepare(tmp.path(), &source)?;
        let cards = Store::open(p.staging.path())?.all()?;
        assert!(cards[0].saved && cards[0].fields[0] == "个人研究");
        assert_eq!(
            c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
            1
        );
        Ok(())
    }
}
