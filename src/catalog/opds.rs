//! Catalogue Kiwix en ligne (API OPDS), lu en streaming.
//!
//! Le flux Atom est parsé événement par événement avec `quick-xml` : le
//! catalogue n'est jamais entièrement chargé en RAM (utile avec 512 Mo).

use anyhow::{Context, Result};
use futures_util::StreamExt;
use quick_xml::events::Event;
use quick_xml::Reader;
use tokio::io::AsyncBufRead;
use tokio_util::io::StreamReader;

/// Un résultat du catalogue.
#[derive(Debug, Clone, Default)]
pub struct CatalogItem {
    pub id: String,
    pub title: String,
    pub language: String,
    /// URL directe du fichier `.zim` (lien `rel=".../open-access"`).
    pub download_url: String,
    /// Taille annoncée en octets, si présente.
    pub size: Option<u64>,
    pub url: String,
}

/// URL d'un `.zim` téléchargeable depuis un lien d'acquisition OPDS.
///
/// La bibliothèque Kiwix annonce deux formes d'URL : le `.zim` direct, ou
/// un **metalink** `<nom>.zim.meta4` (6 Ko de métadonnées : miroirs,
/// sommes de contrôle — l'attribut `length` reste lui la taille du ZIM).
/// Le dépôt de téléchargement doit recevoir le `.zim` lui-même : on
/// retire le suffixe `.meta4` (le serveur redirige ensuite vers un miroir,
/// `Accept-Ranges` conservé → la reprise par `Range` fonctionne).
/// Renvoie `None` si ce n'est pas un `.zim`.
fn zim_url(href: &str) -> Option<String> {
    let base = href.strip_suffix(".meta4").unwrap_or(href);
    base.ends_with(".zim").then(|| base.to_string())
}

/// Client HTTP partagé (réutilise les connexions).
pub struct OpdsClient {
    http: reqwest::Client,
    base: String,
}

impl OpdsClient {
    pub fn new(base: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder().user_agent(concat!("zerokiwix/", env!("CARGO_PKG_VERSION"))).build()?;
        Ok(Self { http, base: base.into() })
    }

    /// Interroge le catalogue et renvoie au plus `count` entrées.
    ///
    /// Paramètres OPDS : `count`, `start` (pagination), `lang`, `q`
    /// (recherche plein texte côté serveur).
    pub async fn search(
        &self,
        query: Option<&str>,
        lang: Option<&str>,
        start: usize,
        count: usize,
    ) -> Result<Vec<CatalogItem>> {
        let mut url = format!("{}/catalog/v2/entries", self.base);
        let mut first = true;
        let mut push = |k: &str, v: &str| {
            if first {
                url.push('?');
                first = false;
            } else {
                url.push('&');
            }
            url.push_str(k);
            url.push('=');
            url.push_str(v);
        };
        push("count", &count.to_string());
        push("start", &start.to_string());
        if let Some(q) = query.filter(|q| !q.trim().is_empty()) {
            push("q", &urlencoding_minimal(q));
        }
        if let Some(l) = lang.filter(|l| !l.trim().is_empty()) {
            push("lang", l);
        }

        self.fetch(url, count).await
    }

    /// Les entrées portant ce nom de contenu (`wikipedia_fr_all`…), pour
    /// retrouver l'adresse d'un fichier entamé dont on n'a que le nom.
    pub async fn by_name(&self, name: &str) -> Result<Vec<CatalogItem>> {
        let url = format!("{}/catalog/v2/entries?count=20&name={}", self.base, urlencoding_minimal(name));
        self.fetch(url, 20).await
    }

    async fn fetch(&self, url: String, count: usize) -> Result<Vec<CatalogItem>> {
        let resp = self.http.get(&url).send().await.with_context(|| format!("GET {url}"))?.error_for_status()?;

        // Stream → AsyncBufRead → Reader : aucun chargement complet.
        let stream = resp.bytes_stream().map(|r| r.map_err(std::io::Error::other));
        parse_feed(StreamReader::new(stream), count).await
    }
}

/// Lit un flux Atom/OPDS, événement par événement, et rend au plus `count`
/// entrées qui ont un lien `.zim`. Les noms d'éléments sont comparés sans leur
/// préfixe (`dc:language`, `dcterms:language`… sont la même chose).
async fn parse_feed<R: AsyncBufRead + Unpin>(reader: R, count: usize) -> Result<Vec<CatalogItem>> {
    let mut xml = Reader::from_reader(reader);
    // Le texte arrive en morceaux autour des entités : on rogne le résultat, pas les morceaux.
    xml.config_mut().trim_text(false);

    let mut items = Vec::with_capacity(count.min(32));
    let mut buf = Vec::new();
    let mut cur: Option<CatalogItem> = None;
    let mut text = String::new();

    loop {
        match xml.read_event_into_async(&mut buf).await? {
            Event::Start(e) | Event::Empty(e) => {
                // Le texte qui précède n'appartient pas à l'élément qui s'ouvre.
                text.clear();
                match e.local_name().as_ref() {
                    "entry" => cur = Some(CatalogItem::default()),
                    "link" => {
                        if let Some(item) = cur.as_mut() {
                            let rel = attr(&e, "rel").unwrap_or_default();
                            let href = attr(&e, "href").unwrap_or_default();
                            if rel.contains("open-access") {
                                // `.zim` ou `.zim.meta4` (metalink) → toujours le `.zim` réel (cf. `zim_url`).
                                if let Some(url) = zim_url(&href) {
                                    item.url = url.clone();
                                    item.download_url = url;
                                    if let Some(len) = attr(&e, "length") {
                                        item.size = len.parse().ok();
                                    }
                                }
                            } else if rel.contains("http://opds-spec.org/image") && item.url.is_empty() {
                                item.url = href;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) => text.push_str(&t),
            // `&amp;`, `&#233;`… arrivent comme des événements à part.
            Event::GeneralRef(r) => match r.resolve_char_ref()? {
                Some(c) => text.push(c),
                None => match &*r {
                    "amp" => text.push('&'),
                    "lt" => text.push('<'),
                    "gt" => text.push('>'),
                    "quot" => text.push('"'),
                    "apos" => text.push('\''),
                    _ => {}
                },
            },
            Event::CData(c) => text.push_str(&c),
            Event::End(e) => match e.local_name().as_ref() {
                "entry" => {
                    if let Some(mut item) = cur.take() {
                        // Le premier lien href non-acquisition sert d'URL page.
                        if item.url.is_empty() {
                            item.url = item.download_url.clone();
                        }
                        if !item.download_url.is_empty() {
                            items.push(item);
                            if items.len() >= count {
                                break;
                            }
                        }
                    }
                    text.clear();
                }
                "title" => {
                    if let Some(item) = cur.as_mut().filter(|i| i.title.is_empty()) {
                        item.title = text.trim().to_string();
                    }
                    text.clear();
                }
                "id" => {
                    if let Some(item) = cur.as_mut().filter(|i| i.id.is_empty()) {
                        item.id = text.trim().to_string();
                    }
                    text.clear();
                }
                "language" => {
                    if let Some(item) = cur.as_mut() {
                        item.language = text.trim().to_string();
                    }
                    text.clear();
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(items)
}

fn attr(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.as_ref() == key).map(|a| a.value.to_string())
}

/// Encodage minimal (UTF-8, suffisant pour les mots de recherche).
fn urlencoding_minimal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <entry>
    <id>urn:uuid:test-1</id>
    <title>Wikipedia FR</title>
    <dc:language>fra</dc:language>
    <link rel="http://opds-spec.org/acquisition/open-access"
          type="application/x-zim" href="https://kiwix.org/wikipedia_fr.zim"
          length="917504"/>
  </entry>
  <entry>
    <id>urn:uuid:test-2</id>
    <title>Wikipedia EN</title>
    <dc:language>eng</dc:language>
    <link rel="http://opds-spec.org/acquisition/open-access"
          type="application/x-zim" href="https://kiwix.org/wikipedia_en.zim"/>
  </entry>
  <entry>
    <id>urn:uuid:test-3</id>
    <title>Pas de lien</title>
  </entry>
  <entry>
    <id>urn:uuid:test-4</id>
    <title>Pokepedia FR</title>
    <dc:language>fra</dc:language>
    <link rel="http://opds-spec.org/acquisition/open-access"
          type="application/x-zim"
          href="https://lb.download.kiwix.org/zim/other/pokepedia_fr.zim.meta4"
          length="278087680"/>
  </entry>
</feed>"#;

    async fn parse(xml: &str) -> Result<Vec<CatalogItem>> {
        parse_feed(xml.as_bytes(), 10).await
    }

    #[tokio::test]
    async fn parses_opds_entries_streaming() {
        let items = parse(SAMPLE).await.unwrap();
        // L'entrée sans lien open-access est ignorée.
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].title, "Wikipedia FR");
        assert_eq!(items[0].language, "fra");
        assert_eq!(items[0].size, Some(917504));
        assert!(items[0].download_url.ends_with("wikipedia_fr.zim"));
        assert_eq!(items[1].language, "eng");
        // Metalink `.zim.meta4` : le suffixe est retiré — on télécharge le
        // `.zim`, jamais le descripteur de 6 Ko ; `length` reste la taille
        // du ZIM.
        assert_eq!(items[2].title, "Pokepedia FR");
        assert_eq!(items[2].download_url, "https://lb.download.kiwix.org/zim/other/pokepedia_fr.zim");
        assert_eq!(items[2].size, Some(278087680));
        assert_eq!(items[1].size, None);
    }

    /// Une entrée dont le seul lien n'est pas un `.zim` n'est pas téléchargeable.
    #[tokio::test]
    async fn an_entry_without_a_zim_link_is_dropped() {
        let xml = r#"<feed><entry><title>A</title>
            <link rel="http://opds-spec.org/acquisition/open-access" href="https://x.org/a.pdf"/>
            </entry><entry><title>B</title>
            <link rel="http://opds-spec.org/image/thumbnail" href="https://x.org/b.png"/>
            </entry></feed>"#;
        assert!(parse(xml).await.unwrap().is_empty());
    }

    /// Le premier titre d'un flux est celui du flux, pas d'une entrée ; les
    /// entités (`&amp;`, `&#233;`) sont décodées ; un autre préfixe de langue passe.
    #[tokio::test]
    async fn feed_title_entities_and_other_prefixes() {
        let xml = r#"<?xml version="1.0"?>
            <feed xmlns="http://www.w3.org/2005/Atom" xmlns:dcterms="http://purl.org/dc/terms/">
              <title>Catalogue</title>
              <updated>2026-12-01</updated>
              <entry>
                <title>Q&amp;A &#233;t&#xE9;</title>
                <updated>2026-11-30</updated>
                <id>urn:uuid:1</id>
                <dcterms:language>fra</dcterms:language>
                <link rel="http://opds-spec.org/acquisition/open-access" href="https://x.org/q.zim" length="12"/>
              </entry>
            </feed>"#;
        let items = parse(xml).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Q&A été");
        assert_eq!(items[0].id, "urn:uuid:1", "le texte d'un autre élément ne s'y glisse pas");
        assert_eq!(items[0].language, "fra");
        assert_eq!(items[0].size, Some(12));
    }

    #[tokio::test]
    async fn an_empty_or_truncated_feed_does_not_panic() {
        assert!(parse("").await.unwrap().is_empty());
        assert!(parse("<feed></feed>").await.unwrap().is_empty());
        let cut = &SAMPLE[..SAMPLE.len() / 2];
        // Soit les entrées entières lues avant la coupure, soit une erreur : jamais de panique.
        if let Ok(items) = parse(cut).await {
            assert!(items.len() <= 2);
            assert!(items.iter().all(|i| !i.download_url.is_empty()));
        }
    }

    /// Une taille illisible n'invente rien, et `count` borne ce qu'on garde.
    #[tokio::test]
    async fn a_bad_length_is_none_and_count_caps_the_result() {
        let link = |n: u32, len: &str| {
            format!(
                r#"<entry><title>T{n}</title><link rel="http://opds-spec.org/acquisition/open-access" href="https://x.org/{n}.zim" length="{len}"/></entry>"#
            )
        };
        let xml = format!("<feed>{}{}{}</feed>", link(1, "abc"), link(2, "5"), link(3, "6"));
        let items = parse_feed(xml.as_bytes(), 2).await.unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].size, None);
        assert_eq!(items[1].size, Some(5));
    }

    #[test]
    fn search_terms_are_percent_encoded() {
        assert_eq!(urlencoding_minimal("été & co"), "%C3%A9t%C3%A9+%26+co");
        assert_eq!(urlencoding_minimal("a-b_c.d~"), "a-b_c.d~");
    }

    #[test]
    fn only_zim_links_count() {
        assert_eq!(zim_url("https://x.org/a.zim").as_deref(), Some("https://x.org/a.zim"));
        assert_eq!(zim_url("https://x.org/a.zim.meta4").as_deref(), Some("https://x.org/a.zim"));
        assert_eq!(zim_url("https://x.org/a.html"), None);
    }
}
