use regex::Regex;
use serde_json::Value;
use std::{process::Command, sync::LazyLock};
static DOI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b10\.[0-9]{4,9}/[-a-z0-9._;()/:+]+").unwrap());
static PMID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\bpmid\s*[:：#-]?\s*|pubmed\.ncbi\.nlm\.nih\.gov/|ncbi\.nlm\.nih\.gov/pubmed/)([1-9][0-9]{0,8})\b").unwrap()
});
pub fn identifiers(text: &str, explicit: bool) -> Vec<String> {
    let mut out = vec![];
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s)
        }
    };
    let mut rest = text.to_string();
    for m in DOI.find_iter(text) {
        let mut v = m.as_str().trim_end_matches(['.', ',', ';', ':', '/']);
        while v.ends_with(')') && v.matches(')').count() > v.matches('(').count() {
            v = &v[..v.len() - 1]
        }
        add(v.to_ascii_lowercase());
        rest.replace_range(m.range(), &" ".repeat(m.len()));
    }
    for c in PMID.captures_iter(&rest) {
        add(c[1].into())
    }
    if explicit {
        for part in rest.split(|c: char| c.is_whitespace() || ",，;；、".contains(c)) {
            let p = part.trim_end_matches('/');
            if !p.is_empty()
                && p.len() <= 9
                && !p.starts_with('0')
                && p.bytes().all(|c| c.is_ascii_digit())
            {
                add(p.into())
            }
        }
    }
    out
}
pub fn valid(id: &str) -> bool {
    !id.is_empty()
        && (if id.starts_with("10.") {
            identifiers(id, false) == [id.to_ascii_lowercase()]
        } else {
            id.len() <= 9 && !id.starts_with('0') && id.bytes().all(|c| c.is_ascii_digit())
        })
}
fn fetch(url: &str) -> Option<Value> {
    use std::os::windows::process::CommandExt;
    let bin = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/curl.exe");
    let o = Command::new(bin)
        .creation_flags(0x08000000)
        .args([
            "-q",
            "-fsS",
            "--proto",
            "=https",
            "--max-filesize",
            "4000000",
            "--max-time",
            "12",
            "--globoff",
            url,
        ])
        .output()
        .ok()?;
    if o.status.success() {
        serde_json::from_slice(&o.stdout).ok()
    } else {
        None
    }
}
pub struct Metadata {
    pub title: String,
    pub source: String,
    pub ids: String,
}
fn string(v: &Value) -> String {
    v.as_str()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn lookup(id: &str) -> Option<Metadata> {
    if !valid(id) {
        return None;
    }
    let doi = id.starts_with("10.");
    let query = if doi {
        format!("DOI:\"{id}\"")
    } else {
        format!("EXT_ID:{id} AND SRC:MED")
    };
    let url = url::Url::parse_with_params(
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search",
        &[
            ("query", query.as_str()),
            ("format", "json"),
            ("pageSize", "2"),
            ("resultType", "core"),
        ],
    )
    .ok()?;
    if let Some(data) = fetch(url.as_str()) {
        for r in data["resultList"]["result"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let p = string(&r["pmid"]);
            let d = string(&r["doi"]);
            let title = string(&r["title"]);
            if !title.is_empty()
                && (if doi {
                    d.eq_ignore_ascii_case(id)
                } else {
                    p == id
                })
            {
                let mut ids = vec![];
                if !p.is_empty() {
                    ids.push(format!("PMID {p}"))
                }
                if !d.is_empty() {
                    ids.push(format!("DOI {d}"))
                }
                return Some(Metadata {
                    title,
                    ids: ids.join(" · "),
                    source: citation(
                        &string(&r["authorString"]),
                        &string(&r["journalInfo"]["journal"]["title"]),
                        &[
                            string(&r["electronicPublicationDate"]),
                            string(&r["journalInfo"]["dateOfPublication"]),
                            string(&r["pubYear"]),
                        ]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or_default(),
                        "Europe PMC",
                    ),
                });
            }
        }
    }
    if doi {
        let encoded: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
        let v = fetch(&format!("https://api.crossref.org/works/{encoded}"))?;
        let m = &v["message"];
        let title = string(&m["title"][0]);
        if !title.is_empty() && string(&m["DOI"]).eq_ignore_ascii_case(id) {
            return Some(Metadata {
                title,
                ids: format!("DOI {id}"),
                source: crossref_citation(m),
            });
        }
    }
    None
}
#[test]
fn recognize() {
    assert_eq!(
        identifiers(
            "PMID: 28898379；https://doi.org/10.1001/JAMA.2017.11470. 37733364",
            true
        ),
        ["10.1001/jama.2017.11470", "28898379", "37733364"]
    );
    assert_eq!(
        identifiers("https://pubmed.ncbi.nlm.nih.gov/28898379/ 2024", false),
        ["28898379"]
    );
    assert!(valid("10.1016/S1470-2045(14)70460-7"));
    assert!(!valid("oops"));
}
#[test]
#[ignore = "explicit online smoke test"]
fn metadata_live() {
    for id in ["28898379", "10.1001/jama.2017.11470"] {
        let m = lookup(id).expect("metadata unavailable");
        assert!(m.title.contains("Z0011"));
        assert!(
            m.source.contains("Giuliano") && m.source.contains("JAMA") && m.source.contains("2017")
        );
        assert!(m.ids.contains("28898379") && m.ids.contains("10.1001/jama.2017.11470"));
        println!("{} {}", m.ids, m.source);
    }
}

pub fn citation(author: &str, journal: &str, date: &str, source: &str) -> String {
    let mut fields = vec![];
    for (label, value) in [("发表", date), ("期刊", journal), ("作者", author)] {
        if !value.is_empty() {
            fields.push(format!("{label} {value}"))
        }
    }
    if !fields.is_empty() {
        fields.push(source.to_string())
    }
    fields.join(" · ")
}
fn crossref_citation(m: &Value) -> String {
    let authors = m["author"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let name = string(&a["name"]);
            if !name.is_empty() {
                name
            } else {
                format!("{} {}", string(&a["given"]), string(&a["family"]))
                    .trim()
                    .to_string()
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let date = ["published-online", "published", "published-print", "issued"]
        .iter()
        .find_map(|key| {
            let parts = m[*key]["date-parts"][0].as_array()?;
            let year = parts.first()?.as_u64()?;
            let mut value = year.to_string();
            for part in parts.iter().skip(1).take(2) {
                value.push_str(&format!("-{:02}", part.as_u64()?))
            }
            Some(value)
        })
        .unwrap_or_default();
    citation(
        &authors,
        &string(&m["container-title"][0]),
        &date,
        "Crossref",
    )
}
#[test]
fn crossref_fields() {
    let v = serde_json::json!({"author":[{"family":"A","given":"Demo"},{"name":"Demo Group"}],"container-title":["Journal"],"published-online":{"date-parts":[[2025,1,2]]}});
    assert_eq!(
        crossref_citation(&v),
        "发表 2025-01-02 · 期刊 Journal · 作者 Demo A, Demo Group · Crossref"
    );
}
