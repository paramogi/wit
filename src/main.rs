mod hills;
mod html;
mod markdown;
mod repo_info;

use anyhow::{Context, Result, bail};
use html::{
    ARCHIVE_FORMATS, COMMITS_PER_PAGE, commits_page, diff_stat, gen_blob, gen_branches, gen_commit,
    gen_commits, gen_index, gen_releases, gen_summary, gen_tags, gen_tree, set_site_nav,
};
use repo_info::{CommitInfo, RepoInfo, archive_name};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    io::{self, ErrorKind, Read},
    iter,
    path::{Path, PathBuf},
    process,
};

const USAGE: &str = "usage: wit [-O owner] [-u repo.git] [--site-nav file] -o outdir repo.git...";

struct Args {
    owner: Option<String>,
    out_dir: PathBuf,
    update: Option<String>,
    site_nav: Option<String>,
    repos: Vec<String>,
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e:#}");
        process::exit(1);
    }
}

fn parse_args() -> Result<Args> {
    let mut owner = None;
    let mut out_dir = None;
    let mut update = None;
    let mut site_nav = None;
    let mut repos = Vec::new();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-O" => owner = Some(args.next().context(USAGE)?),
            "-o" => out_dir = Some(PathBuf::from(args.next().context(USAGE)?)),
            "-u" => update = Some(args.next().context(USAGE)?),
            "--site-nav" => site_nav = Some(args.next().context(USAGE)?),
            s if s.starts_with('-') => bail!(USAGE),
            _ => repos.push(arg),
        }
    }
    let out_dir = out_dir.context(USAGE)?;
    if repos.is_empty() {
        bail!(USAGE);
    }
    Ok(Args {
        owner,
        out_dir,
        update,
        site_nav,
        repos,
    })
}

fn write_file(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(path, contents))
        .with_context(|| path.display().to_string())
}

fn link_file(from: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(dir)
        .and_then(|()| fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop)))
        .with_context(|| to.display().to_string())
}

fn write_archive(repo: &RepoInfo, tag: &str, format: &str, to: &Path) -> Result<()> {
    let dir = to.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let output = process::Command::new("git")
        .arg("--git-dir")
        .arg(repo.git.path())
        .arg("archive")
        .arg(format!("--format={format}"))
        .arg(format!("--prefix={}/", archive_name(&repo.name, tag)))
        .arg("-o")
        .arg(to)
        .arg(format!("refs/tags/{tag}"))
        .output()
        .with_context(|| format!("git archive {tag}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!("git archive {tag}: {}", error.trim());
    }
    Ok(())
}

fn file_sum(path: &Path) -> Result<(usize, String)> {
    let mut file = File::open(path).with_context(|| path.display().to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    let mut bytes = 0;
    loop {
        let n = file
            .read(&mut buf)
            .with_context(|| path.display().to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        bytes += n;
    }
    let sha256 = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((bytes, sha256))
}

fn last_changes<'a>(
    commits: &'a [CommitInfo],
    changes: &HashMap<String, Vec<String>>,
) -> HashMap<String, &'a CommitInfo> {
    let mut last = HashMap::new();
    for commit in commits {
        for path in changes.get(&commit.id).into_iter().flatten() {
            let mut path = path.as_str();
            loop {
                let newest = last.entry(path.to_string()).or_insert(commit);
                if commit.committer_date > newest.committer_date {
                    *newest = commit;
                }
                match path.rsplit_once('/') {
                    Some((dir, _)) => path = dir,
                    None => break,
                }
            }
        }
    }
    last
}

fn commit_times(repo: &RepoInfo) -> Vec<i64> {
    repo.commit_list
        .iter()
        .map(|c| c.committer_date.timestamp())
        .collect()
}

fn page_clash(repo: &RepoInfo) -> Option<String> {
    if let Some(release) = repo
        .releases
        .iter()
        .find(|r| r.tag.split('/').next() == Some("index.html"))
    {
        return Some(format!("release {} clashes with a page", release.tag));
    }
    repo.branches.iter().chain(&repo.tags).find_map(|git_ref| {
        let path = git_ref
            .dirs
            .keys()
            .find(|path| path.rsplit('/').next() == Some("index.html"))?;
        Some(format!("dir {path} in {} clashes with a page", git_ref.dir))
    })
}

fn run() -> Result<()> {
    let args = parse_args()?;
    if let Some(path) = &args.site_nav {
        let text = if path == "-" {
            io::read_to_string(io::stdin()).context("site nav: stdin")?
        } else {
            fs::read_to_string(path).with_context(|| path.clone())?
        };
        set_site_nav(&text)?;
    }
    let update = args
        .update
        .as_ref()
        .map(|path| fs::canonicalize(path).with_context(|| path.clone()))
        .transpose()?;
    let is_update = |path: &str| fs::canonicalize(path).ok() == update;
    if let Some(path) = &args.update
        && !args.repos.iter().any(|repo| is_update(repo))
    {
        bail!("-u {path}: not one of the repos");
    }
    let mut repos: Vec<RepoInfo> = Vec::new();
    for path in &args.repos {
        let repo = RepoInfo::open(path, args.owner.as_deref()).with_context(|| path.clone())?;
        let repo = match repo {
            Ok(repo) => repo,
            Err(reason) => {
                eprintln!("{path}: {reason}, skipped");
                continue;
            }
        };
        if let Some(clash) = page_clash(&repo) {
            eprintln!("{path}: {clash}, skipped");
            continue;
        }
        if let Some(first) = repos.iter().find(|r| r.name == repo.name) {
            bail!(
                "{} and {} are both named {}",
                first.path,
                repo.path,
                repo.name
            );
        }
        repos.push(repo);
    }
    write_file(&args.out_dir.join("index.html"), gen_index(&repos))?;
    for repo in &repos {
        let repo_dir = args.out_dir.join(&repo.name);
        if update.is_some() && !is_update(&repo.path) && repo_dir.exists() {
            continue;
        }
        write_repo(repo, &repo_dir).with_context(|| repo.path.clone())?;
    }
    write_minis(&args.out_dir, &repos)
}

fn write_minis(out_dir: &Path, repos: &[RepoInfo]) -> Result<()> {
    let times: Vec<Vec<i64>> = repos.iter().map(commit_times).collect();
    let first = times.iter().flatten().copied().min().unwrap_or(0);
    let last = times.iter().flatten().copied().max().unwrap_or(0);
    for (repo, times) in repos.iter().zip(&times) {
        let path = out_dir.join(&repo.name).join("mini.png");
        write_file(&path, hills::mini(times, first, last))?;
    }
    Ok(())
}

fn write_repo(repo: &RepoInfo, repo_dir: &Path) -> Result<()> {
    if let Err(e) = fs::remove_dir_all(repo_dir)
        && e.kind() != ErrorKind::NotFound
    {
        return Err(e).with_context(|| repo_dir.display().to_string());
    }
    write_file(
        &repo_dir.join("strip.png"),
        hills::strip(&repo.name, &commit_times(repo)),
    )?;
    let mut sums = Vec::new();
    for release in &repo.releases {
        let release_dir = repo_dir.join("releases").join(&release.tag);
        let mut release_sums = Vec::new();
        for name in &release.files {
            let to = release_dir.join(name);
            link_file(&release.dir.join(name), &to)?;
            release_sums.push(file_sum(&to)?);
        }
        for format in ARCHIVE_FORMATS {
            let to = repo_dir
                .join("archive")
                .join(format!("{}.{format}", release.tag));
            write_archive(repo, &release.tag, format, &to)?;
            release_sums.push(file_sum(&to)?);
        }
        sums.push(release_sums);
    }
    let mut rev = repo.git.revwalk()?;
    if !repo.releases.is_empty() {
        let ahead = repo.read_ahead(&mut rev)?;
        write_file(
            &repo_dir.join("releases").join("index.html"),
            gen_releases(repo, &sums, &ahead),
        )?;
    }
    let refs = || repo.branches.iter().chain(&repo.tags);
    let head_first = refs()
        .filter(|r| r.dir == repo.head_dir)
        .chain(refs().filter(|r| r.dir != repo.head_dir));
    let mut stats = HashMap::new();
    let mut changes = HashMap::new();
    let mut counts = HashMap::new();
    let logs = repo.read_logs(&mut rev)?;
    for git_ref in head_first {
        let commits = repo.read_commits(&mut rev, &git_ref.id)?;
        counts.insert(git_ref.dir.clone(), commits.len());
        for commit in &commits {
            if stats.contains_key(&commit.id) {
                continue;
            }
            let diff = repo.read_diff(&commit.id)?;
            write_file(
                &repo_dir.join("commits").join(&commit.id).join("index.html"),
                gen_commit(repo, git_ref, commit, &diff, commits.len()),
            )?;
            stats.insert(commit.id.clone(), diff_stat(&diff));
            if diff.parents.len() < 2 {
                let paths: Vec<String> = diff
                    .files
                    .iter()
                    .flat_map(|f| iter::once(&f.path).chain(&f.old_path))
                    .cloned()
                    .collect();
                changes.insert(commit.id.clone(), paths);
            }
        }
        let last = last_changes(&commits, &changes);
        let commits_dir = repo_dir.join("commits").join(&git_ref.dir);
        for page in 1..=commits.len().div_ceil(COMMITS_PER_PAGE) {
            write_file(
                &commits_dir.join(commits_page(page)),
                gen_commits(repo, git_ref, &commits, &stats, page),
            )?;
        }
        for dir in git_ref.dirs.values() {
            let tree_dir = repo_dir.join("tree").join(&git_ref.dir).join(&dir.path);
            write_file(
                &tree_dir.join("index.html"),
                gen_tree(repo, git_ref, dir, &last, commits.len()),
            )?;
            let blob_dir = repo_dir.join("blob").join(&git_ref.dir).join(&dir.path);
            for entry in &dir.entries {
                let Some(id) = entry.blob else {
                    continue;
                };
                let blob = repo.git.find_blob(id)?;
                write_file(
                    &blob_dir.join(&entry.name).join("index.html"),
                    gen_blob(
                        repo,
                        git_ref,
                        dir,
                        entry,
                        blob.content(),
                        &last,
                        commits.len(),
                    ),
                )?;
            }
        }
    }
    write_file(
        &repo_dir.join("branches").join("index.html"),
        gen_branches(repo, &logs, &counts),
    )?;
    if !repo.tags.is_empty() {
        write_file(
            &repo_dir.join("tags").join("index.html"),
            gen_tags(repo, &logs, &counts),
        )?;
    }
    let head_last = last_changes(&repo.commit_list, &changes);
    write_file(
        &repo_dir.join("index.html"),
        gen_summary(repo, &head_last, &counts),
    )
}
