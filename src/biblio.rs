use crate::ids::identifiers;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Default)]
pub struct Local {
    pub title: String,
    pub author: String,
    pub journal: String,
    pub date: String,
    pub ids: Vec<String>,
}
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn acceptable(s: &str) -> bool {
    let low = s.to_lowercase();
    (3..=700).contains(&s.chars().count())
        && s.chars().any(char::is_alphabetic)
        && ![
            "untitled",
            "microsoft word",
            "adobe acrobat",
            "无标题",
            "http",
            "doi:",
        ]
        .iter()
        .any(|p| low.starts_with(p))
        && ![".pdf", ".docx", ".doc", ".indd"]
            .iter()
            .any(|p| low.ends_with(p))
}
impl Local {
    fn xmp(&mut self, xml: &str) {
        let Ok(doc) = roxmltree::Document::parse(xml.trim_matches(['\u{feff}', '\0'])) else {
            return;
        };
        let mut authors = vec![];
        for n in doc.descendants().filter(|n| n.is_element()) {
            let name = n.tag_name().name();
            let value = n
                .descendants()
                .filter(|v| v.is_text())
                .filter_map(|v| v.text())
                .map(clean)
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>();
            if let Some(v) = value.first() {
                match name {
                    "title" if acceptable(v) => self.title = v.clone(),
                    "creator"
                        if n.tag_name().namespace() == Some("http://purl.org/dc/elements/1.1/") =>
                    {
                        authors.extend(value)
                    }
                    "publicationName" | "journal_title" | "journalTitle" => {
                        self.journal = v.clone()
                    }
                    "coverDate" | "publicationDate" | "PublicationDate" | "date" => {
                        self.date = v.clone()
                    }
                    "doi" | "DOI" | "identifier" => {
                        self.ids.extend(identifiers(&value.join(" "), false))
                    }
                    "pmid" | "PMID" => self.ids.extend(identifiers(&format!("PMID {v}"), false)),
                    _ => {}
                }
            }
            for a in n.attributes() {
                match a.name() {
                    "doi" | "DOI" => self.ids.extend(identifiers(a.value(), false)),
                    "pmid" | "PMID" => self
                        .ids
                        .extend(identifiers(&format!("PMID {}", a.value()), false)),
                    "publicationName" => self.journal = clean(a.value()),
                    "coverDate" | "publicationDate" => self.date = clean(a.value()),
                    _ => {}
                }
            }
        }
        if !authors.is_empty() {
            self.author = authors.join(", ")
        }
    }
    fn front(&mut self, text: &str) {
        static DATE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(?:published(?: online)?|available online|出版日期|发表日期|在线发表)\s*[:：]?\s*([^\n;]{0,22}?(?:19|20)\d\d(?:[-/.年]\d{1,2}(?:[-/.月]\d{1,2}日?)?)?)").unwrap()
        });
        static REF: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?im)^\s*(references|bibliography|参考文献)\s*$").unwrap()
        });
        static BROKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)(10\.\d{4,9}/)\s+").unwrap());
        let front = REF.split(text).next().unwrap_or("");
        let front = BROKEN.replace_all(front, "$1");
        if self.date.is_empty() {
            if let Some(c) = DATE.captures(&front) {
                self.date = clean(&c[1])
            }
        }
        if self.title.is_empty() {
            if let Some(t) = front.lines().take(14).map(clean).find(|s| {
                let l = s.to_lowercase();
                acceptable(s)
                    && s.chars().count() >= 18
                    && !l.contains("doi")
                    && !l.contains("www.")
                    && !l.contains('@')
                    && !l.starts_with("abstract")
                    && !l.contains("published")
                    && s.matches(',').count() < 3
            }) {
                self.title = t
            }
        }
        // Prefer dedicated metadata over references printed on the front page.
        let candidates = identifiers(&front, false);
        for doi in [false, true] {
            if !self.ids.iter().any(|id| id.starts_with("10.") == doi) {
                self.ids.extend(
                    candidates
                        .iter()
                        .filter(|id| id.starts_with("10.") == doi)
                        .cloned(),
                );
            }
        }
        static AUTHOR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?im)^[ \t]*(?:authors?|作者)[ \t]*[:：][ \t]*([^\r\n]+)").unwrap()
        });
        static JOURNAL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?im)^[ \t]*(?:journal|期刊)[ \t]*[:：][ \t]*([^\r\n]+)").unwrap()
        });
        for (field, re) in [(&mut self.author, &*AUTHOR), (&mut self.journal, &*JOURNAL)] {
            if field.is_empty()
                && let Some(c) = re.captures(&front)
            {
                *field = clean(&c[1])
            }
        }
    }
}
pub fn read(bytes: &[u8]) -> Local {
    let mut out = Local::default();
    let Ok(doc) = lopdf::Document::load_mem(bytes) else {
        return out;
    };
    if let Ok(info) = doc
        .trailer
        .get(b"Info")
        .and_then(|v| doc.dereference(v))
        .and_then(|(_, v)| v.as_dict())
    {
        let field = |k: &[u8]| {
            info.get(k)
                .and_then(lopdf::decode_text_string)
                .map(|s| clean(&s))
                .unwrap_or_default()
        };
        let title = field(b"Title");
        if acceptable(&title) {
            out.title = title
        }
        out.author = field(b"Author");
        out.journal = field(b"Journal");
        out.date = field(b"PublicationDate");
        out.ids = identifiers(
            &format!(
                "{} {} PMID {}",
                field(b"doi"),
                field(b"DOI"),
                field(b"PMID")
            ),
            false,
        );
    }
    if let Ok(xml) = doc
        .catalog()
        .and_then(|v| v.get(b"Metadata"))
        .and_then(|v| doc.dereference(v))
        .and_then(|(_, v)| v.as_stream())
        .and_then(|s| s.get_plain_content())
    {
        if xml.len() < 4_000_000 {
            out.xmp(&String::from_utf8_lossy(&xml))
        }
    }
    out.front(&doc.extract_text(&[1]).unwrap_or_default());
    out.ids.sort();
    out.ids.dedup();
    out
}

#[test]
fn xmp_and_headers() {
    let mut l = Local::default();
    l.xmp(r#"<root xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:p="urn:demo" p:doi="10.1234/DEMO"><dc:title>Demo &amp; Title</dc:title><dc:creator><a>Author A</a><a>Author B</a></dc:creator><p:publicationName>Demo journal</p:publicationName></root>"#);
    l.front("Published online: 2024-05-08\nPMID 12345678\nReferences\n10.1234/cited");
    assert_eq!(l.title, "Demo & Title");
    assert_eq!(l.author, "Author A, Author B");
    assert_eq!(l.journal, "Demo journal");
    assert_eq!(l.date, "2024-05-08");
    assert_eq!(l.ids, ["10.1234/demo", "12345678"]);
    let mut amb = Local::default();
    amb.front("DOI: 10.1234/\nfirst and 10.1234/other");
    assert_eq!(amb.ids.len(), 2)
}
