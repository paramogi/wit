use crate::markdown::{is_markdown, write_markdown};
use crate::repo_info::{
    CommitDiff, CommitInfo, Dir, FileChange, Line, RefInfo, RefLog, RepoInfo, TreeEntry,
    archive_name, join_path,
};

use anyhow::{Result, bail};
use chrono::{DateTime, FixedOffset};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fmt::Write,
    iter,
    sync::OnceLock,
};

static SITE_NAV: OnceLock<Vec<(String, String)>> = OnceLock::new();

const BRAND: &str = "wit";
const FOOTER: &str = "<footer class=\"site-footer\">powered by <a href=\"https://git.paramogi.world/wit/\">wit</a></footer>\n";

const CLONE_URL_BASE: &str = "https://git.paramogi.world/";

const NO_DESCRIPTION: &str = "[no description]";

const BRIEF_COUNT: usize = 5;

const DATE: &str = "%d-%m-%Y";

pub const COMMITS_PER_PAGE: usize = 200;

const SUMMARY_REF_COUNT: usize = 3;

const BYTE_UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];

const README_NAMES: [&str; 2] = ["README.md", "README"];

const MARKDOWN_BOX: &str = "box markdown-body";

pub const ARCHIVE_FORMATS: [&str; 2] = ["zip", "tar.gz"];

const REPO_FILES: [(&str, &str, [&str; 2]); 2] = [
    ("README", "book", README_NAMES),
    ("LICENSE", "law", ["LICENSE", "COPYING"]),
];

const IMAGE_TYPES: [(&str, &str); 6] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
];

const REF_MENU_ROWS: usize = 8;

const REF_CHIPS: usize = 2;

const MAX_LINKS: usize = 40;

const LONG_WORD: usize = 50;

const BASE64_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const ICONS: [(&str, &str); 26] = [
    ("book", include_str!("icons/book.svg")),
    ("law", include_str!("icons/law.svg")),
    ("file-directory", include_str!("icons/file-directory.svg")),
    ("file", include_str!("icons/file.svg")),
    ("file-archive", include_str!("icons/file-archive.svg")),
    (
        "file-symlink-file",
        include_str!("icons/file-symlink-file.svg"),
    ),
    ("file-submodule", include_str!("icons/file-submodule.svg")),
    ("git-branch", include_str!("icons/git-branch.svg")),
    ("git-commit", include_str!("icons/git-commit.svg")),
    ("tag", include_str!("icons/tag.svg")),
    ("release", include_str!("icons/release.svg")),
    ("tree-view", include_str!("icons/tree-view.svg")),
    ("chevron-down", include_str!("icons/chevron-down.svg")),
    ("chevron-right", include_str!("icons/chevron-right.svg")),
    ("chevron-up", include_str!("icons/chevron-up.svg")),
    ("chevron-left", include_str!("icons/chevron-left.svg")),
    ("diff-added", include_str!("icons/diff-added.svg")),
    ("diff-removed", include_str!("icons/diff-removed.svg")),
    ("diff-modified", include_str!("icons/diff-modified.svg")),
    ("diff-renamed", include_str!("icons/diff-renamed.svg")),
    ("link", include_str!("icons/link.svg")),
    ("info", include_str!("icons/info.svg")),
    ("light-bulb", include_str!("icons/light-bulb.svg")),
    ("report", include_str!("icons/report.svg")),
    ("alert", include_str!("icons/alert.svg")),
    ("stop", include_str!("icons/stop.svg")),
];

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Summary,
    Tree,
    Commits,
    Branches,
    Tags,
    Releases,
}

const TABS: [Tab; 6] = [
    Tab::Summary,
    Tab::Tree,
    Tab::Commits,
    Tab::Branches,
    Tab::Tags,
    Tab::Releases,
];

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Summary => "summary",
            Tab::Tree => "files",
            Tab::Commits => "commits",
            Tab::Branches => "branches",
            Tab::Tags => "tags",
            Tab::Releases => "releases",
        }
    }

    fn main_class(self) -> &'static str {
        match self {
            Tab::Summary => "",
            Tab::Tree => "action-code",
            Tab::Commits => "action-commits",
            Tab::Branches => "action-branches",
            Tab::Tags => "",
            Tab::Releases => "action-releases",
        }
    }

    fn href(self, git_ref: &str) -> String {
        match self {
            Tab::Summary => String::new(),
            Tab::Tree => format!("tree/{}/", percent_encode(git_ref)),
            Tab::Commits => format!("commits/{}/", percent_encode(git_ref)),
            Tab::Branches => "branches".to_string(),
            Tab::Tags => "tags".to_string(),
            Tab::Releases => "releases".to_string(),
        }
    }
}

fn repo_tabs(repo: &RepoInfo) -> impl Iterator<Item = Tab> {
    TABS.into_iter().filter(move |&tab| match tab {
        Tab::Tags => !repo.tags.is_empty(),
        Tab::Releases => !repo.releases.is_empty(),
        _ => true,
    })
}

struct RepoNav<'a> {
    repo: &'a RepoInfo,
    git_ref: &'a str,
    tab: Tab,
    depth: usize,
    path: &'a str,
    commits: usize,
}

pub fn icon(name: &str) -> String {
    format!(
        "<svg width=\"16\" height=\"16\" aria-hidden=\"true\"><use href=\"#icon.{name}\"/></svg>"
    )
}

fn ref_icon(git_ref: &RefInfo) -> String {
    if git_ref.is_tag() {
        icon("tag")
    } else {
        icon("git-branch")
    }
}

pub fn escape_str(s: &str) -> String {
    let mut escaped_str = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => escaped_str.push_str("&amp;"),
            '<' => escaped_str.push_str("&lt;"),
            '>' => escaped_str.push_str("&gt;"),
            '"' => escaped_str.push_str("&quot;"),
            '\'' => escaped_str.push_str("&#39;"),
            _ => escaped_str.push(c),
        }
    }
    escaped_str
}

fn format_bytes(bytes: usize) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let round = |value: f64| (value * 10.0 + 0.5).floor() / 10.0;
    let mut value = bytes as f64;
    let mut unit = 0;
    while round(value) >= 999.5 && unit + 1 < BYTE_UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let value = round(value);
    if value < 10.0 {
        format!("{value:.1} {}", BYTE_UNITS[unit])
    } else {
        format!("{value:.0} {}", BYTE_UNITS[unit])
    }
}

pub fn percent_encode(s: &str) -> String {
    let mut encoded = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    encoded
}

fn find_ref<'a>(repo: &'a RepoInfo, dir: &str) -> Option<&'a RefInfo> {
    repo.branches
        .iter()
        .chain(&repo.tags)
        .find(|git_ref| git_ref.dir == dir)
}

fn root_dir(git_ref: &RefInfo) -> Option<&Dir> {
    git_ref.dirs.get("")
}

fn repo_file<'a>(dir: &'a Dir, names: &[&str]) -> Option<&'a TreeEntry> {
    names
        .iter()
        .find_map(|name| dir.entry(name).filter(|e| !e.is_dir))
}

struct DocLink {
    current: &'static str,
    href: String,
    label: &'static str,
    icon: &'static str,
}

fn doc_links(nav: &RepoNav, repo_root: &str) -> Vec<DocLink> {
    let Some(git_ref) = find_ref(nav.repo, nav.git_ref) else {
        return Vec::new();
    };
    let Some(root) = root_dir(git_ref) else {
        return Vec::new();
    };
    REPO_FILES
        .iter()
        .filter_map(|&(label, icon, names)| {
            let path = follow_links(git_ref, &repo_file(root, &names)?.name)?;
            let href = path_href(git_ref, repo_root, &path)?;
            Some(DocLink {
                current: if path == nav.path {
                    " aria-current=\"page\""
                } else {
                    ""
                },
                href: escape_str(&href),
                label,
                icon,
            })
        })
        .collect()
}

fn write_readme(body: &mut String, repo: &RepoInfo, git_ref: &RefInfo, dir: &Dir, repo_root: &str) {
    let Some(path) = repo_file(dir, &README_NAMES)
        .and_then(|entry| follow_links(git_ref, &join_path(&dir.path, &entry.name)))
    else {
        return;
    };
    let Some(entry) = find_file(git_ref, &path) else {
        return;
    };
    let Some(blob) = entry
        .blob
        .filter(|_| entry.lines.is_some())
        .and_then(|id| repo.git.find_blob(id).ok())
    else {
        return;
    };
    body.push_str(
        "\
<div class=\"file-plate\">\n\
<header class=\"subtitle\">\n\
<h2>readme</h2>\n\
</header>\n\
",
    );
    let content = blob.content();
    let markdown = is_markdown(&entry.name);
    write_file_head(body, "", entry, content, markdown);
    if markdown {
        let base = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        write_markdown(body, MARKDOWN_BOX, repo, git_ref, base, repo_root, content);
        write_code(body, content);
    } else {
        body.push_str(&format!(
            "<pre class=\"white-space-bs\">{}</pre>\n",
            escape_str(&String::from_utf8_lossy(content))
        ));
    }
    body.push_str("</div>\n");
}

fn icon_symbols(parts: &[&str]) -> String {
    let used: HashSet<&str> = parts
        .iter()
        .flat_map(|part| {
            part.match_indices("href=\"#icon.")
                .filter_map(|(at, found)| part[at + found.len()..].split('"').next())
        })
        .collect();
    let symbols: String = ICONS
        .iter()
        .filter(|(id, _)| used.contains(id))
        .map(|(id, svg)| {
            let view_box = svg
                .split("viewBox=\"")
                .nth(1)
                .and_then(|s| s.split('"').next());
            let start = svg.find('>').map_or(0, |i| i + 1);
            let end = svg.rfind("</svg>").unwrap_or(svg.len());
            format!(
                "<symbol id=\"icon.{id}\" viewBox=\"{}\">{}</symbol>",
                view_box.unwrap_or_default(),
                &svg[start..end]
            )
        })
        .collect();
    if symbols.is_empty() {
        String::new()
    } else {
        format!("<svg style=\"display: none\" aria-hidden=\"true\">{symbols}</svg>\n")
    }
}

pub fn set_site_nav(text: &str) -> Result<()> {
    let mut tabs = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        match line.split_once(char::is_whitespace) {
            Some((label, url)) if !url.trim().is_empty() => {
                tabs.push((label.to_string(), url.trim().to_string()));
            }
            _ => bail!("site nav: `{line}` is not `label url`"),
        }
    }
    if !tabs.iter().any(|(_, url)| url == ".") {
        bail!("site nav: no line has the url `.` for wit's own tab");
    }
    let _ = SITE_NAV.set(tabs);
    Ok(())
}

fn site_bar(root: &str, current: &str) -> String {
    let home = here(root.to_string());
    let links = match SITE_NAV.get() {
        Some(tabs) => tabs
            .iter()
            .map(|(label, url)| {
                let (href, current) = match url.as_str() {
                    "." => (home.clone(), current),
                    _ => (escape_str(url), ""),
                };
                format!("<a href=\"{href}\"{current}>{}</a>\n", escape_str(label))
            })
            .collect(),
        None => format!("<a href=\"{home}\">{BRAND}</a>\n"),
    };
    format!("<nav class=\"site-bar\" aria-label=\"site\">\n{links}</nav>\n")
}

fn history(repo: &RepoInfo, repo_root: &str) -> String {
    let dates = || repo.commit_list.iter().map(|c| c.committer_date);
    let month = |date: Option<DateTime<FixedOffset>>| {
        date.map(|date| date.format("%b %Y").to_string())
            .unwrap_or_default()
    };
    format!(
        "\
<div class=\"strip\" style=\"-webkit-mask-image:url({repo_root}strip.png);mask-image:url({repo_root}strip.png)\" role=\"img\" aria-label=\"commit history of {}\"></div>\n\
<p class=\"span\"><span>{}</span><span>{}</span></p>\n\
",
        escape_str(&repo.name),
        month(dates().min()),
        month(dates().max())
    )
}

fn wrap_page(title: &str, nav: Option<&RepoNav>, body: &str) -> String {
    let (root, title) = match nav {
        Some(nav) => (
            "../".repeat(nav.depth + 1),
            format!("{} - {title}", nav.tab.label()),
        ),
        None => (String::new(), title.to_string()),
    };
    let mut header;
    let main_class = match nav {
        Some(nav) => {
            let repo_root = "../".repeat(nav.depth);
            let name = escape_str(&nav.repo.name);
            let site_path = format!(
                "<h1 id=\"site_path\"><a href=\"{}\" title=\"{name}\">{}</a></h1>\n",
                here(repo_root.clone()),
                fit_name(&name)
            );
            let docs = doc_links(nav, &repo_root);
            let on_file = docs.iter().any(|doc| !doc.current.is_empty());
            let mut tabs = String::new();
            let mut items = String::new();
            for tab in repo_tabs(nav.repo) {
                let current = match (tab == nav.tab, on_file) {
                    (false, _) => "",
                    (true, false) => " aria-current=\"page\"",
                    (true, true) => " aria-current=\"true\"",
                };
                let count = match tab {
                    Tab::Commits => Some(nav.commits),
                    Tab::Branches => Some(nav.repo.branches.len()),
                    Tab::Tags => Some(nav.repo.tags.len()),
                    Tab::Releases => Some(nav.repo.releases.len()),
                    _ => None,
                };
                let label = tab.label();
                let href = here(format!("{repo_root}{}", tab.href(nav.git_ref)));
                tabs.push_str(&format!(
                    "<a class=\"tab\"{current} href=\"{href}\"><span class=\"tab-label\" data-label=\"{label}\">{label}</span>"
                ));
                items.push_str(&format!("<a href=\"{href}\"{current}><span>{label}</span>"));
                if let Some(count) = count {
                    tabs.push_str(&format!(
                        "<span class=\"tab-count\"><span class=\"vh\">, </span>{count}</span>"
                    ));
                    items.push_str(&format!("<span>{count}</span>"));
                }
                tabs.push_str("</a>\n");
                items.push_str("</a>\n");
            }
            let menu = format!(
                "\
<span class=\"nav-only\">/</span>\n\
<button type=\"button\" class=\"nav-btn\" popovertarget=\"nav-menu\">{}{}{}</button>\n\
<div class=\"ref-menu-list nav-menu\" id=\"nav-menu\" popover>\n{items}</div>\n\
",
                nav.tab.label(),
                icon("chevron-down"),
                icon("chevron-up")
            );
            header = site_bar(&root, " aria-current=\"true\"");
            header.push_str(&history(nav.repo, &repo_root));
            header.push_str(&format!(
                "<header class=\"topbar\">\n<div id=\"header\">\n{site_path}{menu}"
            ));
            if !docs.is_empty() {
                header.push_str(&format!(
                    "<nav class=\"nav-icons docs-{}\" aria-label=\"documents\">\n",
                    docs.len()
                ));
                for doc in &docs {
                    let DocLink {
                        current,
                        href,
                        label,
                        ..
                    } = doc;
                    header.push_str(&format!(
                        "<a{current} href=\"{href}\" aria-label=\"{label}\" title=\"{label}\">{}<span>{label}</span></a>\n",
                        icon(doc.icon)
                    ));
                }
                header.push_str("</nav>\n");
            }
            header.push_str(&format!(
                "</div>\n<nav class=\"repo-tabs\" aria-label=\"repository\">\n{tabs}</nav>\n"
            ));
            if !docs.is_empty() {
                header.push_str("<nav class=\"repo-docs\" aria-label=\"documents\">\n");
                for doc in &docs {
                    let DocLink {
                        current,
                        href,
                        label,
                        ..
                    } = doc;
                    header.push_str(&format!(
                        "<a class=\"doc-link\"{current} href=\"{href}\">{}{label}</a>\n",
                        icon(doc.icon)
                    ));
                }
                header.push_str("</nav>\n");
            }
            header.push_str("</header>\n");
            nav.tab.main_class()
        }
        None => {
            header = site_bar(&root, " aria-current=\"page\"");
            "action-index"
        }
    };
    let main = if main_class.is_empty() {
        "<main>".to_string()
    } else {
        format!("<main class=\"{main_class}\">")
    };
    let icons = icon_symbols(&[&header, body]);
    format!(
        "\
<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{}</title>\n\
<link rel=\"stylesheet\" href=\"{root}style.css\">\n\
<link rel=\"icon\" href=\"{root}favicon.ico\">\n\
</head>\n\
<body>\n\
{icons}\
{header}\
{main}\n\
{body}\
</main>\n\
{FOOTER}\
</body>\n\
</html>\n\
",
        escape_str(&title)
    )
}

fn description(repo: &RepoInfo) -> (&'static str, String) {
    if repo.description.is_empty() {
        (" empty", NO_DESCRIPTION.to_string())
    } else {
        ("", escape_str(&repo.description))
    }
}

pub fn gen_index(repos: &[RepoInfo]) -> String {
    let mut sorted: Vec<&RepoInfo> = repos.iter().collect();
    sorted.sort_by_key(|repo| Reverse(repo.commit_list[0].committer_date));

    let mut body = String::from("<h1 class=\"vh\">repositories</h1>\n<ul class=\"repo-list\">\n");
    for repo in sorted {
        let name = escape_str(&repo.name);
        let dir = percent_encode(&repo.name);
        let links: String = repo_tabs(repo)
            .map(|tab| {
                format!(
                    "<a href=\"{dir}/{}\">{}</a>",
                    tab.href(&repo.head_dir),
                    tab.label()
                )
            })
            .collect();
        let (empty, description) = description(repo);
        body.push_str(&format!(
            "\
<li class=\"repo-row\">\n\
<div class=\"mini\" style=\"-webkit-mask-image:url({dir}/mini.png);mask-image:url({dir}/mini.png)\" aria-hidden=\"true\"></div>\n\
<h2 class=\"flex repo-name\"><a class=\"truncate row-link\" href=\"{dir}/\">{name}</a></h2>\n\
<p class=\"repo-date\"><span class=\"repo-date-label\">last commit </span>{}</p>\n\
<p class=\"repo-desc{empty}\">{description}</p>\n\
<div class=\"repo-links\">{links}</div>\n\
</li>\n\
",
            repo.commit_list[0].committer_date.format(DATE),
        ));
    }
    body.push_str("</ul>\n");

    wrap_page("repositories", None, &body)
}

pub fn gen_summary(
    repo: &RepoInfo,
    last: &HashMap<String, &CommitInfo>,
    counts: &HashMap<String, usize>,
) -> String {
    let nav = RepoNav {
        repo,
        git_ref: &repo.head_dir,
        tab: Tab::Summary,
        depth: 0,
        path: "",
        commits: repo.commit_list.len(),
    };
    let mut body = String::from("<div class=\"summary-layout\">\n<div class=\"summary-main\">\n");
    let head = find_ref(repo, &repo.head_dir);
    if let Some(head) = head
        && let Some(root) = root_dir(head)
    {
        body.push_str(
            "<div class=\"summary-tree\">\n<header class=\"subtitle\">\n<h2 class=\"crumbs\">files</h2>\n</header>\n",
        );
        let cells = dir_head("", head, root, last);
        body.push_str(&ref_bar(repo, head, "", "", &cells, "true"));
        let tree_dir = format!("tree/{}/", repo.head_dir);
        write_listing(&mut body, head, root, "", &tree_dir, last);
        body.push_str("</div>\n");
        write_readme(&mut body, repo, head, root, "");
    }
    body.push_str("</div>\n<aside class=\"summary-side\">\n");

    let meta_row = |key: &str, class: &str, val: &str| {
        let key = if key.is_empty() {
            String::new()
        } else {
            format!("<span class=\"summary-meta-key\">{key}</span>\n")
        };
        format!(
            "<div class=\"summary-meta-row border-b\">\n{key}<span class=\"summary-meta-val{class}\">{val}</span>\n</div>\n"
        )
    };
    let dot = "&nbsp;&centerdot;&nbsp;";
    let newest = &repo.commit_list[0];
    let (empty, description) = description(repo);
    body.push_str(
        "<div class=\"summary-meta-box\">\n<header class=\"subtitle\">\n<h2>about</h2>\n</header>\n<div class=\"box p-0\">\n",
    );
    body.push_str(&meta_row("", empty, &description));
    if !repo.owner.is_empty() {
        body.push_str(&meta_row("owner", " truncate", &escape_str(&repo.owner)));
    }
    let last_commit = format!(
        "{}{dot}{}",
        short_id("", &newest.id),
        newest.committer_date.format(DATE)
    );
    body.push_str(&meta_row("last commit", "", &last_commit));
    if let Some(release) = repo.releases.first() {
        let link = format!(
            "<a href=\"{}\" class=\"release-id\">{}<span class=\"truncate\">{}</span></a>{dot}{}",
            Tab::Releases.href(""),
            icon("release"),
            escape_str(&release.tag),
            release.date.format(DATE)
        );
        body.push_str(&meta_row("latest release", "", &link));
    }
    let clone_url = format!("{CLONE_URL_BASE}{}.git", repo.name);
    body.push_str(&meta_row("clone url", "", &escape_str(&clone_url)));
    body.push_str("</div>\n</div>\n");

    write_briefs(&mut body, repo);
    let order = branch_order(repo);
    let rows: String = repo
        .branches
        .iter()
        .take(SUMMARY_REF_COUNT)
        .map(|r| {
            let n = order
                .iter()
                .position(|b| b.dir == r.dir)
                .unwrap_or_default();
            let href = format!("{}#branch-{}", Tab::Branches.href(""), n + 1);
            let info = commit_link(&format!("commits/{}", r.id), &r.id, &r.summary);
            side_ref_row(
                &ref_icon(r),
                &r.name,
                &href,
                &info,
                &fold_links(r, counts[&r.dir], ""),
                &r.date,
            )
        })
        .collect();
    write_side_list(&mut body, Tab::Branches, &rows);
    let rows: String = repo
        .tags
        .iter()
        .take(SUMMARY_REF_COUNT)
        .enumerate()
        .map(|(n, r)| {
            let href = format!("{}#tag-{}", Tab::Tags.href(""), n + 1);
            side_ref_row(
                &ref_icon(r),
                &r.name,
                &href,
                &escape_str(r.message()),
                &tree_link(r, ""),
                &r.date,
            )
        })
        .collect();
    write_side_list(&mut body, Tab::Tags, &rows);
    let rows: String = repo
        .releases
        .iter()
        .take(SUMMARY_REF_COUNT)
        .enumerate()
        .map(|(n, release)| {
            let href = format!("{}#release-{}", Tab::Releases.href(""), n + 1);
            let files = release.files.len() + ARCHIVE_FORMATS.len();
            let links = format!(
                "<a class=\"flex items-center release-id\" href=\"{href}\">{files} download{}</a>",
                plural(files)
            );
            side_ref_row(
                &icon("release"),
                &release.tag,
                &href,
                &escape_str(&release.title),
                &links,
                &release.date,
            )
        })
        .collect();
    write_side_list(&mut body, Tab::Releases, &rows);
    body.push_str("</aside>\n</div>\n");

    wrap_page(&repo.name, Some(&nav), &body)
}

fn side_ref_row(
    icon: &str,
    name: &str,
    href: &str,
    info: &str,
    links: &str,
    date: &DateTime<FixedOffset>,
) -> String {
    format!(
        "\
<section class=\"px row tree-row border-b side-ref\">\n\
<div class=\"flex items-center gap\"><div class=\"branch-name flex-1 flex items-center\"><a class=\"flex items-center gap row-link\" href=\"{href}\">{icon}<span class=\"truncate\">{}</span></a></div><span class=\"f-links\">{links}</span></div>\n\
<div class=\"flex items-center gap text-xs side-ref-info\"><span class=\"flex-1 truncate\">{info}</span><span>{}</span></div>\n\
</section>\n\
",
        escape_str(name),
        date.format(DATE)
    )
}

fn write_side_list(body: &mut String, tab: Tab, rows: &str) {
    if rows.is_empty() {
        return;
    }
    let label = tab.label();
    body.push_str(&format!(
        "\
<div>\n\
<header class=\"subtitle\">\n\
<h2>{label}</h2>\n\
</header>\n\
<div class=\"box p-0 side-list\">\n\
{rows}\
<div class=\"row side-all px\">\n<a class=\"row-link\" href=\"{}\">all {label}</a>\n</div>\n\
</div>\n\
</div>\n\
",
        tab.href("")
    ));
}

pub fn gen_branches(
    repo: &RepoInfo,
    logs: &HashMap<String, RefLog>,
    counts: &HashMap<String, usize>,
) -> String {
    let heading = format!(
        "branches <span class=\"count\">{}</span>",
        repo.branches.len()
    );
    let head = repo.head_dir.trim_start_matches("heads/");
    let mut rows = String::new();
    for (i, git_ref) in branch_order(repo).iter().enumerate() {
        let log = &logs[&git_ref.dir];
        let caption = if log.new > 0 {
            (
                format!("not on {head}"),
                format!("not on <a href=\"#branch-1\">{}</a>", escape_str(head)),
            )
        } else {
            ("newest commits".to_string(), "newest commits".to_string())
        };
        let parts: Vec<String> = [("ahead", log.new), ("behind", log.behind)]
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(word, n)| format!("{n} commit{} {word}", plural(*n)))
            .collect();
        let meta = if i == 0 {
            "default".to_string()
        } else if parts.is_empty() {
            "even".to_string()
        } else {
            parts.join(", ")
        };
        let links = fold_links(git_ref, counts[&git_ref.dir], "../");
        let body = fold_body(&caption, &links, log, "");
        let id = format!("branch-{}", i + 1);
        let row = ref_fold(git_ref, &id, "", &meta, &body);
        rows.push_str(&fold_box(i, &row));
    }
    gen_refs(repo, Tab::Branches, &fold_page(&heading, &rows))
}

pub fn gen_tags(
    repo: &RepoInfo,
    logs: &HashMap<String, RefLog>,
    counts: &HashMap<String, usize>,
) -> String {
    let heading = format!("tags <span class=\"count\">{}</span>", repo.tags.len());
    let mut rows = String::new();
    for (i, git_ref) in repo.tags.iter().enumerate() {
        let log = &logs[&git_ref.dir];
        let caption = match &log.since {
            Some(older) => {
                let n = repo.tags.iter().position(|t| &t.name == older).unwrap_or(0);
                (
                    format!("{} since {older}", commit_noun(log.new)),
                    format!(
                        "{} since <a href=\"#tag-{}\">{}</a>",
                        commit_noun(log.new),
                        n + 1,
                        escape_str(older)
                    ),
                )
            }
            None => {
                let text = format!("{} in all", commit_noun(log.new));
                (text.clone(), text)
            }
        };
        let links = fold_links(git_ref, counts[&git_ref.dir], "../");
        let meta = format!("{} new commit{}", log.new, plural(log.new));
        let more = if log.new > log.shown.len() {
            format!(
                "<p class=\"f-top\"><a href=\"../{}\">and {} more</a></p>\n",
                Tab::Commits.href(&git_ref.dir),
                log.new - log.shown.len()
            )
        } else {
            String::new()
        };
        let body = fold_body(&caption, &links, log, &more);
        let id = format!("tag-{}", i + 1);
        let row = ref_fold(git_ref, &id, "", &meta, &body);
        rows.push_str(&fold_box(i, &row));
    }
    gen_refs(repo, Tab::Tags, &fold_page(&heading, &rows))
}

fn gen_refs(repo: &RepoInfo, tab: Tab, body: &str) -> String {
    let nav = RepoNav {
        repo,
        git_ref: &repo.head_dir,
        tab,
        depth: 1,
        path: "",
        commits: repo.commit_list.len(),
    };
    wrap_page(&repo.name, Some(&nav), body)
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn commit_noun(n: usize) -> String {
    format!("{n} commit{}", plural(n))
}

fn branch_order(repo: &RepoInfo) -> Vec<&RefInfo> {
    let mut branches: Vec<&RefInfo> = repo.branches.iter().collect();
    branches.sort_by_key(|git_ref| git_ref.dir != repo.head_dir);
    branches
}

fn fold_page(heading: &str, boxes: &str) -> String {
    format!("<header class=\"subtitle\"><h2>{heading}</h2></header>\n{boxes}")
}

fn fold_box(i: usize, row: &str) -> String {
    format!(
        "<div class=\"box{} p-0 f-list\">\n{row}</div>\n",
        if i == 0 { " mt-0" } else { "" }
    )
}

fn tree_link(git_ref: &RefInfo, prefix: &str) -> String {
    format!(
        "<a class=\"flex items-center\" href=\"{prefix}{}\">{}<span>files</span></a>",
        Tab::Tree.href(&git_ref.dir),
        icon("tree-view")
    )
}

fn fold_links(git_ref: &RefInfo, commits: usize, prefix: &str) -> String {
    format!(
        "{}<a class=\"flex items-center\" href=\"{prefix}{}\">{}<span>{}</span></a>",
        tree_link(git_ref, prefix),
        Tab::Commits.href(&git_ref.dir),
        icon("git-commit"),
        commit_count(commits)
    )
}

fn fold_body(caption: &(String, String), links: &str, log: &RefLog, more: &str) -> String {
    let commits: String = log
        .shown
        .iter()
        .map(|commit| {
            let href = format!("../commits/{}", commit.id);
            format!(
                "<li class=\"row\">{}{}</li>\n",
                commit_link(&href, &commit.id, &commit.summary),
                date_cell(&commit.committer_date)
            )
        })
        .collect();
    format!(
        "\
<div class=\"f-top\"><span class=\"truncate\" title=\"{}\">{}</span><span class=\"f-links\">{links}</span></div>\n\
<ol class=\"f-commits\">\n{commits}</ol>\n{more}\
",
        escape_str(&caption.0),
        caption.1
    )
}

fn ref_fold(git_ref: &RefInfo, id: &str, note: &str, meta: &str, body: &str) -> String {
    format!(
        "\
<details class=\"f-item\" open><summary class=\"f-row\"><span class=\"f-chevron\">{}{}</span><span id=\"{id}\" class=\"flex items-center branch-name f-ref\">{}<span class=\"truncate\">{}</span></span><span class=\"f-sub\"><span class=\"f-note truncate\">{}</span><span class=\"f-meta\">{meta}</span><span class=\"f-date\">{}</span></span></summary>\n\
<div class=\"f-body\">\n{body}</div></details>\n\
",
        icon("chevron-right"),
        icon("chevron-down"),
        ref_icon(git_ref),
        escape_str(&git_ref.name),
        escape_str(note),
        git_ref.date.format(DATE)
    )
}

pub fn gen_releases(repo: &RepoInfo, sums: &[Vec<(usize, String)>], ahead: &[usize]) -> String {
    let nav = RepoNav {
        repo,
        git_ref: &repo.head_dir,
        tab: Tab::Releases,
        depth: 1,
        path: "",
        commits: repo.commit_list.len(),
    };

    let mut rows = String::new();
    let head = escape_str(repo.head_dir.trim_start_matches("heads/"));
    for (n, ((release, sums), ahead)) in repo.releases.iter().zip(sums).zip(ahead).enumerate() {
        let Some(tag_n) = repo.tags.iter().position(|t| t.name == release.tag) else {
            continue;
        };
        let tag = &repo.tags[tag_n];
        let title = if release.title.is_empty() {
            String::new()
        } else {
            let title = escape_str(&release.title);
            format!("<span class=\"truncate rel-title\" title=\"{title}\">{title}</span>")
        };
        let downloads = sums.len();
        let links = format!(
            "<a class=\"flex items-center\" href=\"../{}\">{}<span>files</span></a>",
            Tab::Tree.href(&tag.dir),
            icon("tree-view")
        );
        let section = |text: &str, links: &str, inner: &str| {
            let links = if links.is_empty() {
                String::new()
            } else {
                format!("<span class=\"f-links\">{links}</span>")
            };
            format!(
                "<details class=\"f-section\" open><summary class=\"f-top\"><span class=\"f-caption\"><span class=\"f-chevron\">{}{}</span>{text}</span>{links}</summary>\n{inner}</details>\n",
                icon("chevron-right"),
                icon("chevron-down")
            )
        };
        let downloads_text = format!("{downloads} download{}", plural(downloads));
        let mut notes = String::new();
        if !release.notes.is_empty() {
            notes.push_str("<div class=\"f-notes\">\n");
            write_markdown(
                &mut notes,
                "markdown-body",
                repo,
                tag,
                "",
                "../",
                release.notes.as_bytes(),
            );
            notes.push_str("</div>\n");
        }
        let mut files = String::new();
        let dir = percent_encode(&release.tag);
        let (file_sums, archive_sums) = sums.split_at(release.files.len());
        for (name, sum) in release.files.iter().zip(file_sums) {
            let href = format!("{dir}/{}", percent_encode(name));
            files.push_str(&release_row("file", &href, name, name, sum));
        }
        let archive = archive_name(&repo.name, &release.tag);
        for (format, sum) in ARCHIVE_FORMATS.iter().zip(archive_sums) {
            let href = format!("../archive/{dir}.{format}");
            files.push_str(&release_row(
                "file-archive",
                &href,
                &format!("{archive}.{format}"),
                &format!("source code ({format})"),
                sum,
            ));
        }
        let content = if notes.is_empty() {
            section(&downloads_text, &links, &files)
        } else {
            section("release notes", &links, &notes) + &section(&downloads_text, "", &files)
        };
        let count = match *ahead {
            0 => "no commits to".to_string(),
            1 => "1 commit to".to_string(),
            n => format!("{n} commits to"),
        };
        let tag_name = escape_str(&release.tag);
        let since = format!(
            "<span>{count}</span><span class=\"truncate\" title=\"{head}\">{head}</span><span>since</span>"
        );
        let row = format!(
            "\
<details class=\"f-item f-release\" open><summary class=\"f-row\"><span class=\"f-chevron\">{}{}</span><span id=\"release-{}\" class=\"flex items-center branch-name f-ref\">{}<a class=\"truncate f-tag\" href=\"../{}#tag-{}\" title=\"{tag_name}\">{tag_name}</a>{title}</span><span class=\"flex items-center f-side\"><a class=\"flex f-since\" href=\"../{}\">{since}</a><span class=\"dot\"></span>{}</span></summary>\n\
<div class=\"f-body\">\n{content}</div></details>\n\
",
            icon("chevron-right"),
            icon("chevron-down"),
            n + 1,
            icon("release"),
            Tab::Tags.href(""),
            tag_n + 1,
            Tab::Commits.href(&repo.head_dir),
            release.date.format(DATE)
        );
        rows.push_str(&fold_box(n, &row));
    }
    let heading = format!(
        "releases <span class=\"count\">{}</span>",
        repo.releases.len()
    );

    wrap_page(&repo.name, Some(&nav), &fold_page(&heading, &rows))
}

fn release_row(
    icon_name: &str,
    href: &str,
    download: &str,
    label: &str,
    (bytes, sha256): &(usize, String),
) -> String {
    format!(
        "\
<div class=\"flex items-center gap-2 px row tree-row border-b rel-file\">\n\
<div class=\"flex-1 flex items-center rel-name\"><a class=\"flex items-center gap row-link\" download=\"{}\" href=\"{href}\">{}<span class=\"truncate\">{}</span></a></div>\n\
<div class=\"truncate rel-sum\"><span class=\"rel-sum-label\">sha256</span> {sha256}</div>\n\
<div class=\"rel-size\">{}</div>\n\
</div>\n\
",
        escape_str(download),
        icon(icon_name),
        escape_str(label),
        format_bytes(*bytes)
    )
}

fn summary_cell(repo_root: &str, id: &str, summary: &str) -> String {
    let summary = escape_str(summary);
    format!(
        "<div class=\"flex flex-2 tree-commit\"><a class=\"truncate\" href=\"{repo_root}commits/{id}\" title=\"{summary}\">{summary}</a></div>\n"
    )
}

fn commit_link(href: &str, id: &str, summary: &str) -> String {
    let summary = escape_str(summary);
    format!(
        "<a class=\"commit-link row-link\" href=\"{href}\" title=\"{summary}\">{}<span class=\"commit-id\">{}</span><span class=\"dot\"></span><span class=\"truncate\">{summary}</span></a>",
        icon("git-commit"),
        &id[..7]
    )
}

fn commit_cells(repo_root: &str, id: &str, summary: &str, date: &DateTime<FixedOffset>) -> String {
    format!(
        "\
<div class=\"flex flex-2 tree-commit\">{}</div>\n\
{}\
",
        commit_link(&format!("{repo_root}commits/{id}"), id, summary),
        date_cell(date)
    )
}

fn short_id(repo_root: &str, id: &str) -> String {
    format!(
        "<a href=\"{repo_root}commits/{id}\" class=\"commit-id\">{}{}</a>",
        icon("git-commit"),
        &id[..7]
    )
}

fn date_cell(date: &DateTime<FixedOffset>) -> String {
    format!("<div class=\"tree-date\">{}</div>\n", date.format(DATE))
}

fn format_zoned(date: &DateTime<FixedOffset>, format: &str) -> String {
    let seconds = date.offset().local_minus_utc();
    let sign = if seconds < 0 { '-' } else { '+' };
    let (hours, minutes) = (seconds.abs() / 3600, seconds.abs() % 3600 / 60);
    let zone = match (hours, minutes) {
        (0, 0) => String::new(),
        (_, 0) => format!("{sign}{hours}"),
        _ => format!("{sign}{hours}:{minutes:02}"),
    };
    format!("{}&nbsp;UTC{zone}", date.format(format))
}

fn tree_depth(git_ref: &RefInfo, dir: &Dir) -> usize {
    1 + join_path(&git_ref.dir, &dir.path).split('/').count()
}

fn last_details(repo_root: &str, last: &HashMap<String, &CommitInfo>, path: &str) -> String {
    last.get(path).map_or_else(String::new, |commit| {
        commit_cells(
            repo_root,
            &commit.id,
            &commit.summary,
            &commit.committer_date,
        )
    })
}

pub fn gen_tree(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    dir: &Dir,
    last: &HashMap<String, &CommitInfo>,
    commits: usize,
) -> String {
    let depth = tree_depth(git_ref, dir);
    let nav = RepoNav {
        repo,
        git_ref: &git_ref.dir,
        tab: Tab::Tree,
        depth,
        path: "",
        commits,
    };
    let repo_root = "../".repeat(depth);

    let cells = dir_head(&repo_root, git_ref, dir, last);
    let mut body = format!(
        "<div class=\"file-box\">\n{}{}",
        path_heading(repo, git_ref, &dir.path, &repo_root),
        ref_bar(repo, git_ref, &dir.path, &repo_root, &cells, "page")
    );
    write_listing(&mut body, git_ref, dir, &repo_root, "", last);
    body.push_str("</div>\n");
    write_readme(&mut body, repo, git_ref, dir, &repo_root);

    let title = format!("{}/{}", repo.name, git_ref.name);
    wrap_page(&title, Some(&nav), &body)
}

pub fn gen_blob(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    dir: &Dir,
    entry: &TreeEntry,
    content: &[u8],
    last: &HashMap<String, &CommitInfo>,
    commits: usize,
) -> String {
    let depth = tree_depth(git_ref, dir) + 1;
    let path = join_path(&dir.path, &entry.name);
    let nav = RepoNav {
        repo,
        git_ref: &git_ref.dir,
        tab: Tab::Tree,
        depth,
        path: &path,
        commits,
    };
    let repo_root = "../".repeat(depth);
    let details = last_details(&repo_root, last, &path);

    let mut body = format!(
        "<div class=\"file-plate file-page\">\n{}",
        path_heading(repo, git_ref, &path, &repo_root)
    );
    let views = has_source_view(entry);
    let lead = ref_cells(repo, git_ref, &path, &repo_root, &details, "page");
    write_file_head(&mut body, &lead, entry, content, views);
    let text = entry.lines.is_some();
    match image_type(&entry.name) {
        Some(mime) => body.push_str(&format!(
            "<div class=\"box\"><img src=\"{}\" alt=\"{}\"></div>\n",
            data_uri(mime, content),
            escape_str(&entry.name)
        )),
        None if text && is_markdown(&entry.name) => write_markdown(
            &mut body,
            MARKDOWN_BOX,
            repo,
            git_ref,
            &dir.path,
            &repo_root,
            content,
        ),
        _ if text => write_code(&mut body, content),
        _ => body.push_str(
            "<pre class=\"chroma\"><code><span class=\"cl\">cannot display</span></code></pre>\n",
        ),
    }
    if views {
        write_code(&mut body, content);
    }
    body.push_str("</div>\n");

    let title = format!("{}/{}/{path}", repo.name, git_ref.name);
    wrap_page(&title, Some(&nav), &body)
}

fn write_file_head(body: &mut String, lead: &str, entry: &TreeEntry, content: &[u8], views: bool) {
    if views {
        body.push_str(
            "\
<input type=\"radio\" class=\"vh\" name=\"view\" id=\"view-source\">\n\
<input type=\"radio\" class=\"vh\" name=\"view\" id=\"view-rendered\" checked>\n\
<div class=\"buttons flex view-switch\"><label for=\"view-source\">source</label>\n\
<label for=\"view-rendered\">rendered</label></div>\n\
",
        );
    }
    let mut details = Vec::new();
    if let Some(n) = entry.lines {
        let s = if n == 1 { "" } else { "s" };
        details.push(unit_span(&n.to_string(), &format!("line{s}"), "l"));
    }
    let bytes = entry.bytes.map(format_bytes).unwrap_or_default();
    let (value, unit) = bytes.split_once(' ').unwrap_or((&bytes, ""));
    let long = match unit {
        "B" if value == "1" => "byte",
        "B" => "bytes",
        "kB" => "kilobytes",
        "MB" => "megabytes",
        "GB" => "gigabytes",
        _ => "terabytes",
    };
    details.push(unit_span(value, long, unit));
    if let Some((width, height)) =
        image_type(&entry.name).and_then(|mime| image_size(mime, content))
    {
        details.push(format!("<span>{width}x{height}px</span>\n"));
    }
    body.push_str(&format!(
        "<div class=\"flex items-center file-head\">\n{lead}<div class=\"file-sizes\">\n"
    ));
    for shown in 1..=details.len() {
        let hidden = if shown < details.len() {
            " aria-hidden=\"true\""
        } else {
            ""
        };
        let strut = if shown > 1 {
            "<span class=\"fs-strut\"></span>\n"
        } else {
            ""
        };
        body.push_str(&format!(
            "<div class=\"fs-layer\"{hidden}>\n{strut}<div class=\"flex gap file-size\">\n{}</div>\n</div>\n",
            details[..shown].concat()
        ));
    }
    body.push_str("</div>\n</div>\n");
}

fn unit_span(value: &str, long: &str, short: &str) -> String {
    format!(
        "<span>{value} <span class=\"unit-long\">{long}</span><span class=\"unit-short\">{short}</span></span>\n"
    )
}

fn page_href(page: usize, to: usize) -> String {
    let up = if page == 1 { "" } else { "../" };
    here(if to == 1 {
        up.to_string()
    } else {
        format!("{up}{to}")
    })
}

fn here(href: String) -> String {
    if href.is_empty() {
        "./".to_string()
    } else {
        href
    }
}

pub fn commits_page(page: usize) -> String {
    if page == 1 {
        "index.html".to_string()
    } else {
        format!("{page}/index.html")
    }
}

pub fn gen_commits(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    all: &[CommitInfo],
    stats: &HashMap<String, String>,
    page: usize,
) -> String {
    let depth = 1 + git_ref.dir.split('/').count() + usize::from(page > 1);
    let nav = RepoNav {
        repo,
        git_ref: &git_ref.dir,
        tab: Tab::Commits,
        depth,
        path: "",
        commits: all.len(),
    };
    let repo_root = "../".repeat(depth);
    let total = all.len();
    let start = (page - 1) * COMMITS_PER_PAGE;
    let end = total.min(start + COMMITS_PER_PAGE);
    let commits = &all[start..end];
    let count = if page > 1 {
        format!(
            "<span class=\"font-bold\">{}&ndash;{end}</span> of {total} commits",
            start + 1
        )
    } else if end < total {
        format!("<span class=\"font-bold\">{end}</span> of {total} commits")
    } else {
        commit_count(total)
    };

    let mut body = format!(
        "\
<div class=\"log\">\n\
<div class=\"box flex items-center gap m-0\">\n\
{}\
<div class=\"ml-auto log-count\">{count}</div>\n\
</div>\n\
",
        ref_menu(repo, git_ref, &repo_root, Tab::Commits, "", "page")
    );
    let mut day = String::new();
    let mut month = String::new();
    let mut menus = 1;
    for commit in commits {
        let date = commit.committer_date.format(DATE).to_string();
        let joined = if date == day {
            " joined"
        } else {
            if !day.is_empty() {
                body.push_str("</div>\n");
            }
            let new_month = commit.committer_date.format("%B %Y").to_string();
            if new_month != month {
                body.push_str(&format!("<h2 class=\"month\">{new_month}</h2>\n"));
                month = new_month;
            }
            body.push_str(&format!(
                "<div class=\"log-day\">\n<div class=\"text-xs log-date\">{}</div>\n",
                commit.committer_date.format("%d")
            ));
            ""
        };
        let labels = ref_labels(repo, &commit.id, &repo_root, &mut menus);
        write_commit_row(
            &mut body,
            commit,
            Some(&stats[&commit.id]),
            &labels,
            &repo_root,
            joined,
            &format_zoned(&commit.committer_date, "%H:%M"),
        );
        day = date;
    }
    body.push_str("</div>\n");
    let pages = total.div_ceil(COMMITS_PER_PAGE);
    if pages > 1 {
        body.push_str(&commits_pager(page, pages));
    }
    body.push_str("</div>\n");

    let title = format!("{}/{}", repo.name, git_ref.name);
    wrap_page(&title, Some(&nav), &body)
}

fn diff_summary(diff: &CommitDiff) -> (String, String) {
    if diff.files.is_empty() {
        return ("no changes".to_string(), String::new());
    }
    let s = if diff.files.len() == 1 { "" } else { "s" };
    (
        format!("<strong>{}</strong> file{s} changed", diff.files.len()),
        format!(
            "<span class=\"color-green\">+{}</span>, <span class=\"color-red\">-{}</span>",
            diff.files.iter().map(|f| f.added).sum::<usize>(),
            diff.files.iter().map(|f| f.removed).sum::<usize>()
        ),
    )
}

pub fn diff_stat(diff: &CommitDiff) -> String {
    if diff.files.is_empty() {
        return "no changes".to_string();
    }
    format!(
        "<span class=\"color-green\">+{}</span> <span class=\"color-red\">-{}</span>",
        diff.files.iter().map(|f| f.added).sum::<usize>(),
        diff.files.iter().map(|f| f.removed).sum::<usize>()
    )
}

fn break_long_words(text: &str) -> String {
    text.split_inclusive(char::is_whitespace)
        .map(|piece| {
            let word = piece.trim_end();
            if word.chars().count() <= LONG_WORD {
                return escape_str(piece);
            }
            format!(
                "<span class=\"long-word\">{}</span>{}",
                escape_str(word),
                &piece[word.len()..]
            )
        })
        .collect()
}

pub fn gen_commit(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    commit: &CommitInfo,
    diff: &CommitDiff,
    commits: usize,
) -> String {
    let nav = RepoNav {
        repo,
        git_ref: &git_ref.dir,
        tab: Tab::Commits,
        depth: 2,
        path: "",
        commits,
    };
    let short = &commit.id[..7];
    let parents: Vec<String> = diff
        .parents
        .iter()
        .map(|id| format!("<a href=\"../{id}\">{}{}</a>", icon("git-commit"), &id[..7]))
        .collect();
    let parents = match parents.len() {
        0 => String::new(),
        1 => format!(
            "<span class=\"ml-auto commit-parent\">parent {}</span>",
            parents[0]
        ),
        _ => format!(
            "<span class=\"ml-auto commit-parent\">parents {}</span>",
            parents.join(", ")
        ),
    };
    let format = "%d-%m-%Y&nbsp;%H:%M";
    let rest = commit
        .message
        .trim()
        .split_once("\n\n")
        .map_or("", |(_, rest)| rest.trim());
    let message_body = if rest.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"white-space-bs commit-body\">{}</div>\n",
            break_long_words(rest)
        )
    };

    let mut body = format!(
        "\
<div class=\"file-box commit-box\">\n{}<div class=\"box commit-head\">\n\
<div class=\"commit-msg\">\n\
<div class=\"flex flex-wrap commit-top\"><span class=\"commit-id\">{}{short}</span>{parents}</div>\n\
<div class=\"commit-title\">{}</div>\n\
{message_body}\
</div>\n\
<div class=\"commit-meta\">\n\
<div>author</div>\n\
<div>{} &lt;{}&gt; on {}</div>\n\
<div>committer</div>\n\
<div>{} &lt;{}&gt; on {}</div>\n\
</div>\n\
</div>\n\
",
        plate("details"),
        icon("git-commit"),
        break_long_words(&commit.summary),
        escape_str(&commit.author_name),
        escape_str(&commit.author_email),
        format_zoned(&commit.author_date, format),
        escape_str(&commit.committer_name),
        escape_str(&commit.committer_email),
        format_zoned(&commit.committer_date, format)
    );
    let (changed, totals) = diff_summary(diff);
    body.push_str(&format!(
        "<div class=\"box joined commit-files\">\n<div class=\"flex items-center gap commit-changes\"><span>{changed}</span><span class=\"ml-auto\">{totals}</span></div>\n"
    ));
    for (n, file) in diff.files.iter().enumerate() {
        body.push_str(&format!(
            "<div class=\"flex items-center gap\"><a class=\"flex items-center gap\" href=\"#diff-{n}\">{}<span>{}</span></a><div class=\"ml-auto diff-stat\">{}</div></div>\n",
            status_icon(file.status),
            change_path(file),
            file_stat(file)
        ));
    }
    body.push_str("</div>\n</div>\n");
    for (n, file) in diff.files.iter().enumerate() {
        body.push_str(&format!(
            "\
<div class=\"file-plate diff\" id=\"diff-{n}\">\n{}<div class=\"flex items-center file-head diff-head\">\n\
<div class=\"flex-1 flex items-center\"><a class=\"flex items-center gap\" href=\"#diff-{n}\">{}<span class=\"truncate\">{}</span></a></div>\n\
<div class=\"diff-stat\">{}</div>\n\
</div>\n\
",
            plate("diff"),
            status_icon(file.status),
            change_path(file),
            file_stat(file)
        ));
        match file.binary {
            Some((old, new)) => {
                let sizes = match file.status {
                    'A' => format_bytes(new),
                    'D' => format_bytes(old),
                    _ => format!("{} &rarr; {}", format_bytes(old), format_bytes(new)),
                };
                body.push_str(&format!(
                    "<div class=\"box joined\">binary file, {sizes}</div>\n"
                ));
            }
            None if !file.lines.is_empty() => write_diff(&mut body, n, &file.lines),
            None if file.status == 'R' => {
                body.push_str("<div class=\"box joined\">renamed without changes</div>\n")
            }
            None => {}
        }
        body.push_str("</div>\n");
    }

    let title = format!("{}/{short}: {}", repo.name, commit.summary);
    wrap_page(&title, Some(&nav), &body)
}

fn plate(name: &str) -> String {
    format!(
        "<header class=\"subtitle\">\n<h2 class=\"crumbs\"><span class=\"here\">{name}</span></h2>\n</header>\n"
    )
}

fn status_icon(status: char) -> String {
    let (name, class, title) = match status {
        'A' => ("diff-added", " color-green", "added"),
        'D' => ("diff-removed", " color-red", "deleted"),
        'R' => ("diff-renamed", "", "renamed"),
        'T' => ("diff-modified", " color-orange", "type changed"),
        _ => ("diff-modified", " color-orange", "modified"),
    };
    format!(
        "<span class=\"flex{class}\" title=\"{title}\" role=\"img\" aria-label=\"{title}\">{}</span>",
        icon(name)
    )
}

fn file_stat(file: &FileChange) -> String {
    format!(
        "<span class=\"color-green\">+{}</span>, <span class=\"color-red\">-{}</span>",
        file.added, file.removed
    )
}

fn change_path(file: &FileChange) -> String {
    match &file.old_path {
        Some(old) => format!("{} &rarr; {}", escape_str(old), escape_str(&file.path)),
        None => escape_str(&file.path),
    }
}

fn write_diff(body: &mut String, n: usize, lines: &[Line]) {
    let max = lines.iter().filter_map(|l| l.old.max(l.new)).max();
    let width = max.unwrap_or(0).to_string().len();
    let number = |body: &mut String, side: &str, num: Option<u32>| {
        let _ = match num {
            Some(num) => write!(
                body,
                "<a class=\"ln\" id=\"d{n}-{side}{num}\" href=\"#d{n}-{side}{num}\" tabindex=\"-1\">{num:>width$}</a>"
            ),
            None => write!(body, "<span class=\"ln\">{:width$}</span>", ""),
        };
    };
    body.push_str("<pre class=\"chroma joined\"><code>");
    for line in lines {
        let text = escape_str(&line.text);
        let (class, text, old, new) = match line.origin {
            '@' => ("", format!("<span class=\"gu\">{text}</span>"), None, None),
            '+' => (" gi", format!("+{text}"), None, line.new),
            '-' => (" gd", format!("-{text}"), line.old, None),
            ' ' => ("", format!(" {text}"), line.old, line.new),
            _ => ("", "\\ No newline at end of file\n".to_string(), None, None),
        };
        let _ = write!(body, "<span class=\"line{class}\">");
        number(body, "L", old);
        number(body, "R", new);
        body.push_str("<span class=\"cl\">");
        push_line(body, &text);
        body.push_str("</span></span>");
    }
    body.push_str("</code></pre>\n");
}

fn commits_pager(page: usize, pages: usize) -> String {
    let arrow = |n: usize, label: &str, name: &str| {
        format!(
            "<a href=\"{}\" title=\"{label}\" aria-label=\"{label}\">{}</a>\n",
            page_href(page, n),
            icon(name)
        )
    };
    let mut pager =
        String::from("<nav class=\"buttons flex flex-wrap pager\" aria-label=\"pages\">\n");
    if page > 1 {
        pager.push_str(&arrow(page - 1, "previous page", "chevron-left"));
    }
    let mut shown = 0;
    for n in 1..=pages {
        if n != 1 && n != pages && n.abs_diff(page) > 1 {
            continue;
        }
        if n > shown + 1 {
            pager.push_str("<span class=\"pager-gap\">&hellip;</span>\n");
        }
        if n == page {
            pager.push_str(&format!("<span aria-current=\"page\">{n}</span>\n"));
        } else {
            pager.push_str(&format!("<a href=\"{}\">{n}</a>\n", page_href(page, n)));
        }
        shown = n;
    }
    if page < pages {
        pager.push_str(&arrow(page + 1, "next page", "chevron-right"));
    }
    pager.push_str("</nav>\n");
    pager
}

fn has_source_view(entry: &TreeEntry) -> bool {
    entry.lines.is_some() && (image_type(&entry.name).is_some() || is_markdown(&entry.name))
}

fn blob_href(git_ref: &RefInfo, path: &str) -> String {
    percent_encode(&format!("blob/{}/{path}", git_ref.dir))
}

pub fn path_href(git_ref: &RefInfo, repo_root: &str, path: &str) -> Option<String> {
    let path = follow_links(git_ref, path)?;
    if git_ref.dirs.contains_key(&path) {
        let href = Tab::Tree.href(&join_path(&git_ref.dir, &path));
        return Some(format!("{repo_root}{href}"));
    }
    let entry = find_entry(git_ref, &path)?;
    if entry.blob.is_some() {
        return Some(format!("{repo_root}{}", blob_href(git_ref, &path)));
    }
    entry.commit.as_ref()?;
    git_ref
        .submodules
        .iter()
        .filter(|(module, _)| *module == path)
        .find_map(|(_, url)| web_url(url))
}

fn web_url(url: &str) -> Option<String> {
    if url.starts_with("https://") {
        return Some(url.to_string());
    }
    let (host, path) = match url.strip_prefix("ssh://git@") {
        Some(rest) => rest
            .split_once('/')
            .filter(|(host, _)| !host.contains(':'))?,
        None => url
            .strip_prefix("git@")?
            .split_once(':')
            .filter(|(host, _)| !host.contains('/'))?,
    };
    let path = path.trim_start_matches('/');
    (!host.is_empty() && !path.is_empty()).then(|| format!("https://{host}/{path}"))
}

pub fn follow_links(git_ref: &RefInfo, path: &str) -> Option<String> {
    let mut path = path.to_string();
    let mut dir_only = false;
    for _ in 0..=MAX_LINKS {
        let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let link = find_entry(git_ref, &path).and_then(|entry| entry.link.as_deref());
        match link {
            Some(target) if target.is_empty() || target.starts_with('/') => return None,
            Some(target) => {
                dir_only |= target.ends_with('/');
                path = resolve_path(dir, target)?;
            }
            None => {
                let is_dir = git_ref.dirs.contains_key(&path);
                return (is_dir || !dir_only).then_some(path);
            }
        }
    }
    None
}

pub fn resolve_path(base: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn find_entry<'a>(git_ref: &'a RefInfo, path: &str) -> Option<&'a TreeEntry> {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    git_ref.dirs.get(dir)?.entry(name)
}

pub fn find_file<'a>(git_ref: &'a RefInfo, path: &str) -> Option<&'a TreeEntry> {
    find_entry(git_ref, path).filter(|entry| entry.blob.is_some())
}

pub fn data_uri(mime: &str, content: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(content))
}

pub fn image_type(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    IMAGE_TYPES
        .iter()
        .find(|(known, _)| ext.eq_ignore_ascii_case(known))
        .map(|(_, mime)| *mime)
}

fn image_size(mime: &str, content: &[u8]) -> Option<(usize, usize)> {
    if mime != "image/svg+xml" {
        let size = imagesize::blob_size(content).ok()?;
        return Some((size.width, size.height));
    }
    let text = String::from_utf8_lossy(content);
    let start = text.find("<svg")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let number = |value: &str| value.trim().trim_end_matches("px").parse::<f64>().ok();
    if let (Some(width), Some(height)) = (
        attr(tag, "width").and_then(number),
        attr(tag, "height").and_then(number),
    ) {
        return Some((width.round() as usize, height.round() as usize));
    }
    let view_box: Vec<f64> = attr(tag, "viewBox")?
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match view_box[..] {
        [_, _, width, height] => Some((width.round() as usize, height.round() as usize)),
        _ => None,
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name).map(|i| from + i) {
        from = i + name.len();
        if !tag[..i].ends_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let Some(value) = tag[from..].strip_prefix('=') else {
            continue;
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        return value[1..].find(quote).map(|end| &value[1..1 + end]);
    }
    None
}

fn base64(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| chunk.get(i).copied().unwrap_or(0);
        let n = u32::from_be_bytes([0, byte(0), byte(1), byte(2)]);
        for i in 0..4 {
            if i <= chunk.len() {
                encoded.push(BASE64_CHARS[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}

fn ref_bar(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    path: &str,
    repo_root: &str,
    head: &str,
    current: &str,
) -> String {
    format!(
        "<div class=\"box flex items-center gap ref-bar\">\n{}</div>\n",
        ref_cells(repo, git_ref, path, repo_root, head, current)
    )
}

fn ref_cells(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    path: &str,
    repo_root: &str,
    head: &str,
    current: &str,
) -> String {
    let mut cells = ref_menu(repo, git_ref, repo_root, Tab::Tree, path, current);
    if !head.is_empty() {
        cells.push_str(&format!(
            "<div class=\"flex items-center gap ref-commit\">\n{head}</div>\n"
        ));
    }
    cells
}

fn dir_head(
    repo_root: &str,
    git_ref: &RefInfo,
    dir: &Dir,
    last: &HashMap<String, &CommitInfo>,
) -> String {
    if dir.path.is_empty() {
        commit_cells(repo_root, &git_ref.id, &git_ref.summary, &git_ref.date)
    } else {
        last_details(repo_root, last, &dir.path)
    }
}

fn path_heading(repo: &RepoInfo, git_ref: &RefInfo, path: &str, repo_root: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let crumbs: Vec<String> = iter::once(repo.name.as_str())
        .chain(parts.iter().copied())
        .enumerate()
        .map(|(up, name)| {
            let name = escape_str(name);
            if up == parts.len() {
                format!("<span class=\"here\">{name}</span>")
            } else {
                let dir = join_path(&git_ref.dir, &parts[..up].join("/"));
                format!("<a href=\"{repo_root}{}\">{name}</a>", Tab::Tree.href(&dir))
            }
        })
        .collect();
    format!(
        "<header class=\"subtitle\">\n<h2 class=\"crumbs\">{}</h2>\n</header>\n",
        crumbs.join(" <span class=\"sep\">/</span> ")
    )
}

fn fit_name(name: &str) -> String {
    format!(
        "<span class=\"fit-name\"><span class=\"fit-full\"><i>&#8203;</i><span>{name}</span></span><span class=\"fit-cut\" aria-hidden=\"true\"><span class=\"truncate\">{name}</span><span class=\"fit-dots\">…</span></span></span>"
    )
}

fn commit_count(commits: usize) -> String {
    let s = if commits == 1 { "" } else { "s" };
    format!("<span class=\"font-bold\">{commits}</span> commit{s}")
}

fn menu_target(git_ref: &RefInfo, path: &str) -> (String, bool) {
    if find_file(git_ref, path).is_some() {
        return (blob_href(git_ref, path), true);
    }
    let mut dir = path;
    while !dir.is_empty() && !git_ref.dirs.contains_key(dir) {
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    (Tab::Tree.href(&join_path(&git_ref.dir, dir)), dir == path)
}

fn ref_menu(
    repo: &RepoInfo,
    git_ref: &RefInfo,
    repo_root: &str,
    tab: Tab,
    path: &str,
    current: &str,
) -> String {
    let name = escape_str(&git_ref.name);
    let label = match tab {
        Tab::Tree => fit_name(&name),
        _ => format!("<span class=\"truncate\">{name}</span>"),
    };
    let mut menu = format!(
        "\
<div class=\"ref-menu\">\n\
<button type=\"button\" class=\"ref-btn\" popovertarget=\"ref-menu\" aria-label=\"{name}, switch branch or tag\">{}{label}{}{}</button>\n\
<div class=\"ref-menu-list\" id=\"ref-menu\" popover>\n\
",
        ref_icon(git_ref),
        icon("chevron-down"),
        icon("chevron-up")
    );
    let list = |class: &str, refs: &[RefInfo]| -> String {
        let long = if refs.len() > REF_MENU_ROWS {
            " long"
        } else {
            ""
        };
        let entries: String = refs
            .iter()
            .map(|r| {
                let active = if r.dir == git_ref.dir {
                    format!(" aria-current=\"{current}\"")
                } else {
                    String::new()
                };
                let (href, found) = match tab {
                    Tab::Tree => menu_target(r, path),
                    _ => (tab.href(&r.dir), true),
                };
                let kind = if r.is_tag() {
                    "tag"
                } else {
                    "branch"
                };
                let (missing, title) = if found {
                    ("", String::new())
                } else {
                    (" missing", format!(" title=\"not in this {kind}\""))
                };
                format!(
                    "<a class=\"flex items-center gap{missing}\"{title}{active} href=\"{repo_root}{href}\">{}{}</a>\n",
                    ref_icon(r),
                    escape_str(&r.name)
                )
            })
            .collect();
        format!("<div class=\"{class} buttons{long}\">\n{entries}</div>\n")
    };
    if !repo.tags.is_empty() {
        let (branches, tags) = if git_ref.is_tag() {
            ("", " checked")
        } else {
            (" checked", "")
        };
        menu.push_str(&format!(
            "\
<input type=\"radio\" class=\"vh\" name=\"ref-kind\" id=\"ref-branches\"{branches}>\n\
<input type=\"radio\" class=\"vh\" name=\"ref-kind\" id=\"ref-tags\"{tags}>\n\
<div class=\"ref-kinds buttons flex\"><label for=\"ref-branches\">branches</label><label for=\"ref-tags\">tags</label></div>\n\
{}\
",
            list("ref-tags", &repo.tags)
        ));
    }
    menu.push_str(&list("ref-branches", &repo.branches));
    menu.push_str("</div>\n</div>\n");
    menu
}

fn write_code(body: &mut String, content: &[u8]) {
    let text = escape_str(&String::from_utf8_lossy(content));
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let width = lines.len().to_string().len();
    let _ = write!(
        body,
        "<pre class=\"chroma\" style=\"--ln: {width}ch\"><code>"
    );
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        let (text, newline) = match line.strip_suffix('\n') {
            Some(text) => (text, "\n"),
            None => (*line, ""),
        };
        let _ = write!(
            body,
            "<span class=\"line\"><a class=\"ln\" id=\"L{n}\" href=\"#L{n}\" tabindex=\"-1\">{n:>width$}</a><span class=\"cl\">"
        );
        push_line(body, text);
        body.push_str("</span>");
        body.push_str(newline);
        body.push_str("</span>");
    }
    body.push_str("</code></pre>\n");
}

fn push_line(body: &mut String, text: &str) {
    for (i, piece) in text.split('\r').enumerate() {
        if i > 0 && !piece.starts_with('\n') {
            body.push('\n');
        }
        body.push_str(piece);
    }
}

fn write_listing(
    body: &mut String,
    git_ref: &RefInfo,
    dir: &Dir,
    repo_root: &str,
    tree_dir: &str,
    last: &HashMap<String, &CommitInfo>,
) {
    body.push_str("<div class=\"box p-0 joined\">\n");
    if !dir.path.is_empty() {
        body.push_str(&format!(
            "\
<div class=\"flex items-center gap-2 px row tree-row border-b up-row\">\n\
<div class=\"flex-1 tree-path flex items-center\">\n\
<a class=\"flex items-center gap row-link\" href=\"../\" title=\"parent folder\">{}<span class=\"truncate\">..</span></a>\n\
</div>\n\
</div>\n\
",
            icon("file-directory")
        ));
    }
    for entry in &dir.entries {
        let name = &entry.name;
        let path = join_path(&dir.path, name);
        let link = |icon_name: &str, href: String, text: String| {
            format!(
                "<a class=\"flex items-center gap row-link\" href=\"{}\">{}<span class=\"truncate\">{text}</span></a>",
                escape_str(&href),
                icon(icon_name)
            )
        };
        let leads = |icon_name: &str, text: String| match path_href(git_ref, repo_root, &path) {
            Some(href) => link(icon_name, href, text),
            None => format!(
                "<span class=\"flex items-center gap\">{}<span class=\"truncate\">{text}</span></span>",
                icon(icon_name)
            ),
        };
        let last_change = match last.get(&path) {
            Some(commit) => format!(
                "{}{}",
                summary_cell(repo_root, &commit.id, &commit.summary),
                date_cell(&commit.committer_date)
            ),
            None => {
                "<div class=\"flex flex-2 tree-commit\"></div>\n<div class=\"tree-date\"></div>\n"
                    .to_string()
            }
        };
        let name = if entry.is_dir {
            let href = percent_encode(&format!("{tree_dir}{name}/"));
            link("file-directory", href, escape_str(name))
        } else if let Some(target) = &entry.link {
            let text = format!("{} &rarr; {}", escape_str(name), escape_str(target));
            leads("file-symlink-file", text)
        } else if let Some(commit) = &entry.commit {
            let text = format!("{} @ {}", escape_str(name), &commit[..7]);
            leads("file-submodule", text)
        } else {
            leads("file", escape_str(name))
        };
        body.push_str(&format!(
            "\
<div class=\"flex items-center gap-2 px row tree-row border-b\">\n\
<div class=\"flex-1 tree-path flex items-center\">\n\
{name}\n\
</div>\n\
{last_change}\
</div>\n\
"
        ));
    }
    body.push_str("</div>\n");
}

fn ref_labels(repo: &RepoInfo, id: &str, repo_root: &str, menus: &mut usize) -> String {
    let mut refs: Vec<&RefInfo> = repo
        .branches
        .iter()
        .chain(&repo.tags)
        .filter(|git_ref| git_ref.id == id)
        .collect();
    if refs.is_empty() {
        return String::new();
    }
    refs.sort_by(|a, b| RefInfo::newest_first(a, b));
    let link = |git_ref: &&RefInfo| {
        (
            format!("{repo_root}{}", Tab::Tree.href(&git_ref.dir)),
            format!("{}{}", ref_icon(git_ref), escape_str(&git_ref.name)),
        )
    };
    let chips: String = refs
        .iter()
        .take(REF_CHIPS)
        .map(|git_ref| {
            let (href, text) = link(git_ref);
            format!("<a class=\"chip flex\" href=\"{href}\"><code>{text}</code></a>\n")
        })
        .collect();
    let entries: String = refs
        .iter()
        .map(|git_ref| {
            let (href, text) = link(git_ref);
            format!("<a class=\"flex items-center gap\" href=\"{href}\">{text}</a>\n")
        })
        .collect();
    *menus += 1;
    let n = *menus;
    let s = if refs.len() == 1 { "" } else { "s" };
    format!(
        "\
<div class=\"chips text-xs\">\n{chips}</div>\n\
<div class=\"ref-menu ref-more text-xs\">\n\
<button type=\"button\" class=\"ref-btn\" popovertarget=\"ref-more-{n}\">{} ref{s}{}{}</button>\n\
<div class=\"ref-menu-list buttons\" id=\"ref-more-{n}\" popover>\n{entries}</div>\n\
</div>\n\
",
        refs.len(),
        icon("chevron-down"),
        icon("chevron-up")
    )
}

fn write_commit_row(
    body: &mut String,
    commit: &CommitInfo,
    stat: Option<&str>,
    labels: &str,
    repo_root: &str,
    joined: &str,
    date: &str,
) {
    let href = format!("{repo_root}commits/{}", commit.id);
    let stat = stat
        .map(|stat| format!("<div class=\"commit-stat\"><div>{stat}</div></div>\n"))
        .unwrap_or_default();
    body.push_str(&format!(
        "\
<div class=\"box m-0 row commit-row{joined}\">\n\
<div class=\"flex flex-wrap items-center gap text-xs commit-info\">\n\
<div class=\"flex items-center commit-by\">\n\
<span class=\"truncate\">{}</span>\n\
<span>{date}</span>\n\
</div>\n\
{stat}\
</div>\n\
<div class=\"flex items-center commit-line\">\n\
<div class=\"flex commit-summary\">{}</div>\n\
{labels}\
</div>\n\
</div>\n\
",
        escape_str(&commit.author_name),
        commit_link(&href, &commit.id, &commit.summary)
    ));
}

fn write_briefs(body: &mut String, repo: &RepoInfo) {
    body.push_str("<div>\n<header class=\"subtitle\">\n<h2>commits</h2>\n</header>\n");
    let mut menus = 1;
    for (n, commit) in repo.commit_list.iter().take(BRIEF_COUNT).enumerate() {
        let joined = if n == 0 { "" } else { " joined" };
        let labels = ref_labels(repo, &commit.id, "", &mut menus);
        let date = commit.committer_date.format(DATE).to_string();
        write_commit_row(body, commit, None, &labels, "", joined, &date);
    }
    body.push_str(&format!(
        "\
<div class=\"box m-0 joined row side-all px\">\n\
<a class=\"row-link\" href=\"{}\">all commits</a>\n\
</div>\n\
</div>\n\
",
        Tab::Commits.href(&repo.head_dir)
    ));
}
