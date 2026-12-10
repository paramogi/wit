use crate::html::{
    data_uri, escape_str, find_file, follow_links, icon, image_type, path_href, percent_encode,
    resolve_path,
};
use crate::repo_info::{RefInfo, RepoInfo};

use math_core::{LatexToMathML, MathCoreConfig, MathDisplay};
use pulldown_cmark::{
    BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
    html::push_html,
};
use std::collections::{HashMap, HashSet};
use std::thread;

const PAGE_IDS: [&str; 8] = [
    "header",
    "site_path",
    "ref-menu",
    "ref-branches",
    "ref-tags",
    "view-source",
    "view-rendered",
    "nav-menu",
];

const NUMBERED_PAGE_IDS: [&str; 2] = ["ref-more-", "release-"];

const MAX_FORMULA: usize = 2000;

const MATH_STACK: usize = 32 << 20;

struct RawHeading {
    start: usize,
    level: u8,
    open_end: usize,
    close: usize,
    close_end: usize,
    has_id: bool,
    text: String,
    label: String,
}

pub struct Source<'a> {
    pub repo: &'a RepoInfo,
    pub git_ref: &'a RefInfo,
    pub base: &'a str,
    pub repo_root: &'a str,
}

pub fn page_ids() -> HashSet<String> {
    PAGE_IDS.iter().map(|id| id.to_string()).collect()
}

pub fn is_markdown(name: &str) -> bool {
    name == "README"
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
}

pub fn write_markdown(
    body: &mut String,
    class: &str,
    source: &Source,
    used: &mut HashSet<String>,
    content: &[u8],
) {
    let &Source {
        repo,
        git_ref,
        base,
        repo_root,
    } = source;
    let text = String::from_utf8_lossy(content);
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let text = escape_dollars(text.into_owned(), options);
    let parsed = Parser::new_ext(&text, options).map(|mut event| {
        match &mut event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) if *link_type != LinkType::Email => {
                if let Some(url) = link_target(git_ref, base, repo_root, dest_url) {
                    *dest_url = url.into();
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                if let Some(url) = image_data(repo, git_ref, base, dest_url) {
                    *dest_url = url.into();
                }
            }
            Event::InlineHtml(html) => {
                *html = rewrite_html(html, repo, git_ref, base, repo_root).into();
            }
            _ => {}
        }
        event
    });
    let mut events: Vec<Event> = Vec::new();
    let mut html: Option<String> = None;
    let html_block =
        |block: String| Event::Html(rewrite_html(&block, repo, git_ref, base, repo_root).into());
    for event in parsed {
        if let Event::Html(line) = &event {
            html.get_or_insert_default().push_str(line);
            continue;
        }
        events.extend(html.take().map(html_block));
        events.push(event);
    }
    events.extend(html.map(html_block));
    let events = gather_footnotes(events, used);
    let mut ids = heading_ids(&events, used).into_iter();
    let mut html_events = Vec::with_capacity(events.len());
    let mut heading_end: Option<String> = None;
    let mut math_block: Option<String> = None;
    let mut in_image = false;
    for event in events {
        match event {
            Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => {
                in_image = matches!(event, Event::Start(_));
                html_events.push(event);
            }
            Event::InlineMath(latex) if !in_image => {
                html_events.push(math_event(&latex, MathDisplay::Inline, "$"));
            }
            Event::DisplayMath(latex) if !in_image => {
                html_events.push(math_event(&latex, MathDisplay::Block, "$$"));
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) if &*lang == "math" => {
                math_block = Some(String::new());
            }
            Event::Text(text) if math_block.is_some() => {
                math_block.get_or_insert_default().push_str(&text);
            }
            Event::End(TagEnd::CodeBlock) if math_block.is_some() => {
                let latex = math_block.take().unwrap_or_default();
                match mathml(&latex, MathDisplay::Block) {
                    Some(math) => {
                        html_events.push(Event::Html(format!("<p>{math}</p>\n").into()));
                    }
                    None => html_events.extend([
                        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced("math".into()))),
                        Event::Text(latex.into()),
                        Event::End(TagEnd::CodeBlock),
                    ]),
                }
            }
            Event::Start(Tag::Heading {
                level,
                classes,
                attrs,
                ..
            }) => {
                let (id, label) = ids.next().unwrap_or_default();
                let level = lower_level(level);
                if id.is_empty() {
                    html_events.push(Event::Start(Tag::Heading {
                        level,
                        id: None,
                        classes,
                        attrs,
                    }));
                } else {
                    let n = level as usize;
                    html_events.push(Event::Html(
                        format!("<div class=\"markdown-heading\"><h{n} id=\"{id}\">").into(),
                    ));
                    heading_end = Some(format!("</h{n}>{}</div>\n", anchor_link(&id, &label)));
                }
            }
            Event::End(TagEnd::Heading(level)) => html_events.push(match heading_end.take() {
                Some(end) => Event::Html(end.into()),
                None => Event::End(TagEnd::Heading(lower_level(level))),
            }),
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                let (name, label, icon_name) = match kind {
                    BlockQuoteKind::Note => ("note", "Note", "info"),
                    BlockQuoteKind::Tip => ("tip", "Tip", "light-bulb"),
                    BlockQuoteKind::Important => ("important", "Important", "report"),
                    BlockQuoteKind::Warning => ("warning", "Warning", "alert"),
                    BlockQuoteKind::Caution => ("caution", "Caution", "stop"),
                };
                html_events.push(Event::Html(
                    format!(
                        "<blockquote class=\"markdown-alert markdown-alert-{name}\">\n<p class=\"markdown-alert-title\">{}{label}</p>\n",
                        icon(icon_name)
                    )
                    .into(),
                ));
            }
            Event::Html(html) => {
                let lower = html.to_ascii_lowercase();
                let mut linked = String::with_capacity(html.len());
                let mut copied = 0;
                for heading in raw_headings(&html) {
                    let (id, label) = if heading.has_id {
                        Default::default()
                    } else {
                        ids.next().unwrap_or_default()
                    };
                    let in_summary = lower[..heading.start].rfind("<summary")
                        > lower[..heading.start].rfind("</summary");
                    let wrap = !id.is_empty() && !in_summary;
                    let n = (heading.level + 1).min(6);
                    linked.push_str(&html[copied..heading.start]);
                    if wrap {
                        linked.push_str("<div class=\"markdown-heading\">");
                    }
                    linked.push_str(&format!(
                        "<h{n}{}",
                        &html[heading.start + 3..heading.open_end]
                    ));
                    if !id.is_empty() {
                        linked.push_str(&format!(" id=\"{id}\""));
                    }
                    linked.push_str(&format!(
                        ">{}</h{n}>",
                        &html[heading.open_end + 1..heading.close]
                    ));
                    if !id.is_empty() {
                        linked.push_str(&anchor_link(&id, &label));
                    }
                    if wrap {
                        linked.push_str("</div>");
                    }
                    copied = heading.close_end;
                }
                linked.push_str(&html[copied..]);
                html_events.push(Event::Html(linked.into()));
            }
            _ => html_events.push(event),
        }
    }
    body.push_str(&format!("<div class=\"{class}\">"));
    push_html(body, html_events.into_iter());
    body.push_str("</div>\n");
}

fn escape_dollars(mut text: String, options: Options) -> String {
    while text.contains('$') {
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let found: Vec<usize> = Parser::new_ext(&text, options)
            .into_offset_iter()
            .filter(|(event, _)| matches!(event, Event::InlineMath(_)))
            .filter_map(|(_, range)| {
                if word(text[..range.start].chars().next_back()) {
                    Some(range.start)
                } else {
                    word(text[range.end..].chars().next()).then(|| range.end - 1)
                }
            })
            .collect();
        if found.is_empty() {
            break;
        }
        for at in found.into_iter().rev() {
            text.insert(at, '\\');
        }
    }
    text
}

fn mathml(latex: &str, display: MathDisplay) -> Option<String> {
    if latex.len() > MAX_FORMULA {
        return None;
    }
    let convert = || {
        let converter = LatexToMathML::new(MathCoreConfig::default(), Vec::new()).ok()?;
        let math = converter.convert_with_local_state(latex.trim(), display);
        Some(math.ok()?.mathml)
    };
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(MATH_STACK);
        thread.spawn_scoped(scope, convert).ok()?.join().ok()?
    })
}

fn math_event<'a>(latex: &str, display: MathDisplay, delimiter: &str) -> Event<'a> {
    let inner = latex
        .strip_prefix('`')
        .and_then(|latex| latex.strip_suffix('`'));
    match mathml(inner.unwrap_or(latex), display) {
        Some(math) => Event::InlineHtml(math.into()),
        None => Event::Text(format!("{delimiter}{latex}{delimiter}").into()),
    }
}

fn gather_footnotes<'a>(events: Vec<Event<'a>>, used: &mut HashSet<String>) -> Vec<Event<'a>> {
    let mut main = Vec::with_capacity(events.len());
    let mut definitions: HashMap<String, Vec<Event>> = HashMap::new();
    let mut referenced: Vec<(String, String, usize)> = Vec::new();
    let mut definition: Option<(String, Vec<Event>)> = None;
    for event in events {
        let event = match event {
            Event::Start(Tag::FootnoteDefinition(label)) => {
                definition = Some((label.to_string(), Vec::new()));
                continue;
            }
            Event::End(TagEnd::FootnoteDefinition) => {
                if let Some((label, body)) = definition.take() {
                    definitions.entry(label).or_insert(body);
                }
                continue;
            }
            Event::FootnoteReference(label) => {
                let i = match referenced.iter().position(|(seen, ..)| *seen == *label) {
                    Some(i) => i,
                    None => {
                        let name = footnote_name(&label, used);
                        referenced.push((label.to_string(), name, 0));
                        referenced.len() - 1
                    }
                };
                referenced[i].2 += 1;
                let (_, name, count) = &referenced[i];
                let number = i + 1;
                Event::InlineHtml(
                    format!(
                        "<sup class=\"footnote-reference\" id=\"{}\"><a href=\"#{}\">[{number}]</a></sup>",
                        escape_str(&footnote_ref_id(name, *count)),
                        percent_encode(&format!("fn-{name}"))
                    )
                    .into(),
                )
            }
            event => event,
        };
        match &mut definition {
            Some((_, body)) => body.push(event),
            None => main.push(event),
        }
    }
    if referenced.is_empty() {
        return main;
    }
    main.push(Event::Html("<section class=\"footnotes\">\n<ol>\n".into()));
    for (label, name, count) in referenced {
        used.extend((1..=count).map(|k| footnote_ref_id(&name, k)));
        let mut body = definitions.remove(&label).unwrap_or_default();
        let arrows: String = (1..=count)
            .map(|k| {
                let number = if k == 1 {
                    String::new()
                } else {
                    format!("<sup>{k}</sup>")
                };
                format!(
                    " <a href=\"#{}\" class=\"footnote-backref\">↩\u{FE0E}{number}</a>",
                    percent_encode(&footnote_ref_id(&name, k))
                )
            })
            .collect();
        let at = if matches!(body.last(), Some(Event::End(TagEnd::Paragraph))) {
            body.len() - 1
        } else {
            body.len()
        };
        body.insert(at, Event::InlineHtml(arrows.into()));
        main.push(Event::Html(
            format!("<li id=\"{}\">\n", escape_str(&format!("fn-{name}"))).into(),
        ));
        main.extend(body);
        main.push(Event::Html("</li>\n".into()));
    }
    main.push(Event::Html("</ol>\n</section>\n".into()));
    main
}

fn footnote_name(label: &str, used: &mut HashSet<String>) -> String {
    let mut name = label.to_string();
    let mut n = 0;
    while !used.insert(format!("fn-{name}")) {
        n += 1;
        name = format!("{label}-{n}");
    }
    name
}

fn footnote_ref_id(label: &str, k: usize) -> String {
    if k == 1 {
        format!("fnref-{label}")
    } else {
        format!("fnref-{label}-{k}")
    }
}

fn heading_ids(events: &[Event], used: &mut HashSet<String>) -> Vec<(String, String)> {
    let mut texts = Vec::new();
    let mut heading: Option<String> = None;
    for event in events {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => {
                if let Some(heading) = &mut heading {
                    heading.push_str(text);
                }
            }
            Event::End(TagEnd::Heading(_)) => texts.extend(heading.take().map(|text| {
                let label = escape_str(&text);
                (text, label)
            })),
            Event::Html(html) => texts.extend(
                raw_headings(html)
                    .into_iter()
                    .filter(|heading| !heading.has_id)
                    .map(|heading| (heading.text, heading.label)),
            ),
            _ => {}
        }
    }
    texts
        .into_iter()
        .map(|(text, label)| {
            let slug: String = text
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                .map(|c| if c == ' ' { '-' } else { c })
                .collect();
            let mut id = slug.clone();
            let mut n = 0;
            while !slug.is_empty() && (used.contains(&id) || numbered_page_id(&id)) {
                n += 1;
                id = format!("{slug}-{n}");
            }
            used.insert(id.clone());
            (id, label)
        })
        .collect()
}

fn numbered_page_id(id: &str) -> bool {
    NUMBERED_PAGE_IDS.iter().any(|prefix| {
        id.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn is_entity(rest: &str) -> bool {
    rest.split_once(';').is_some_and(|(name, _)| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#')
    })
}

fn lower_level(level: HeadingLevel) -> HeadingLevel {
    HeadingLevel::try_from(level as usize + 1).unwrap_or(HeadingLevel::H6)
}

fn raw_headings(html: &str) -> Vec<RawHeading> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut headings = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<h") {
        let start = from + i;
        from = start + 2;
        let Some(&level @ b'1'..=b'6') = bytes.get(from) else {
            continue;
        };
        if !bytes
            .get(from + 1)
            .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace())
        {
            continue;
        }
        let Some(open_end) = lower[from..].find('>').map(|i| from + i) else {
            break;
        };
        let close_tag = format!("</h{}", level as char);
        let Some(close) = lower[open_end..].find(&close_tag).map(|i| open_end + i) else {
            break;
        };
        let Some(close_end) = lower[close..].find('>').map(|i| close + i + 1) else {
            break;
        };
        from = close;
        let has_id = lower[start..open_end]
            .split_whitespace()
            .any(|attr| attr.starts_with("id="));
        let inner = &html[open_end + 1..close];
        let mut label = String::new();
        let mut in_tag = false;
        for (at, c) in inner.char_indices() {
            if in_tag {
                in_tag = c != '>';
            } else if c == '<' {
                in_tag = true;
            } else if c == '&' && is_entity(&inner[at + 1..]) {
                label.push('&');
            } else {
                label.push_str(&escape_str(&c.to_string()));
            }
        }
        let mut text = String::new();
        let mut until = None;
        for c in inner.chars() {
            match until {
                Some(end) if c == end => until = None,
                Some(';') if !c.is_ascii_alphanumeric() && c != '#' => {
                    until = None;
                    text.push(c);
                }
                Some(_) => {}
                None if c == '<' => until = Some('>'),
                None if c == '&' => until = Some(';'),
                None => text.push(c),
            }
        }
        headings.push(RawHeading {
            start,
            level: level - b'0',
            open_end,
            close,
            close_end,
            has_id,
            text: text.trim().to_string(),
            label: label.trim().to_string(),
        });
    }
    headings
}

fn anchor_link(id: &str, label: &str) -> String {
    format!(
        "<a class=\"anchor\" href=\"#{id}\" aria-label=\"{label}, link to this section\">{}</a>",
        icon("link")
    )
}

fn rewrite_html(
    html: &str,
    repo: &RepoInfo,
    git_ref: &RefInfo,
    base: &str,
    repo_root: &str,
) -> String {
    let bytes = html.as_bytes();
    let mut rewritten = String::with_capacity(html.len());
    let mut copied = 0;
    for i in 1..bytes.len() {
        if i < copied || !bytes[i - 1].is_ascii_whitespace() {
            continue;
        }
        let starts = |attr: &str| {
            bytes[i..]
                .get(..attr.len())
                .is_some_and(|b| b.eq_ignore_ascii_case(attr.as_bytes()))
        };
        let Some(attr) = ["src=", "srcset=", "href="]
            .into_iter()
            .find(|attr| starts(attr))
        else {
            continue;
        };
        let start = i + attr.len();
        let Some(&quote) = bytes.get(start).filter(|&&q| q == b'"' || q == b'\'') else {
            continue;
        };
        let Some(len) = html[start + 1..].find(quote as char) else {
            continue;
        };
        let value = &html[start + 1..start + 1 + len];
        let target = match attr {
            "src=" => image_data(repo, git_ref, base, value).map(|data| escape_str(&data)),
            "srcset=" => rewrite_srcset(repo, git_ref, base, value),
            _ => link_target(git_ref, base, repo_root, value).map(|link| escape_str(&link)),
        };
        if let Some(target) = target {
            rewritten.push_str(&html[copied..start + 1]);
            rewritten.push_str(&target);
            copied = start + 1 + len;
        }
    }
    rewritten.push_str(&html[copied..]);
    rewritten
}

fn rewrite_srcset(repo: &RepoInfo, git_ref: &RefInfo, base: &str, srcset: &str) -> Option<String> {
    let mut rewritten = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(i) = srcset[at..].find(|c: char| !c.is_ascii_whitespace() && c != ',') {
        let start = at + i;
        let end = srcset[start..]
            .find(|c: char| c.is_ascii_whitespace())
            .map_or(srcset.len(), |i| start + i);
        let url = srcset[start..end].trim_end_matches(',');
        if let Some(data) = image_data(repo, git_ref, base, url) {
            rewritten.push_str(&srcset[copied..start]);
            rewritten.push_str(&data);
            copied = start + url.len();
        }
        at = if start + url.len() < end {
            end
        } else {
            srcset[end..].find(',').map_or(srcset.len(), |i| end + i)
        };
    }
    if copied == 0 {
        return None;
    }
    rewritten.push_str(&srcset[copied..]);
    Some(rewritten)
}

fn link_target(git_ref: &RefInfo, base: &str, repo_root: &str, url: &str) -> Option<String> {
    let path = repo_path(base, url.split(['?', '#']).next()?)?;
    let fragment = url
        .split_once('#')
        .map(|(_, fragment)| format!("#{fragment}"))
        .unwrap_or_default();
    Some(format!(
        "{}{fragment}",
        path_href(git_ref, repo_root, &path)?
    ))
}

fn image_data(repo: &RepoInfo, git_ref: &RefInfo, base: &str, url: &str) -> Option<String> {
    let path = repo_path(base, url.split(['?', '#']).next()?)?;
    let path = follow_links(git_ref, &path)?;
    let mime = image_type(&path)?;
    let blob = repo.git.find_blob(find_file(git_ref, &path)?.blob?).ok()?;
    Some(data_uri(mime, blob.content()))
}

fn repo_path(base: &str, url: &str) -> Option<String> {
    if url.is_empty() || url.starts_with("//") || url.split('/').next()?.contains(':') {
        return None;
    }
    let url = percent_decode(url)?;
    resolve_path(if url.starts_with('/') { "" } else { base }, &url)
}

fn percent_decode(s: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let hex = s
            .get(i + 1..i + 3)
            .filter(|hex| s.as_bytes()[i] == b'%' && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                i += 3;
            }
            None => {
                bytes.push(s.as_bytes()[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(bytes).ok()
}
