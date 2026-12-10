A lightweight, static Git web frontend written in Rust.

## Installation

```
make
sudo make install
```

libgit2 and git are needed at runtime.

## Usage:

```sh
wit [-O owner] [-u repo] [--site-nav file] -o outdir repos...
```

It will generate static html pages for the listed repos into `outdir`.

- `-o outdir`: the site dir.
- `-O owner`: the owner shown for repos whose `owner` file is missing or empty.
- `-u repo`: rebuild only this repo plus any listed repo that has no pages yet.
- `--site-nav file`: your own links for the bar above every page, which otherwise only links to the index. Pass it `-` to read from stdin.

Each repo can have a `description` and an `owner` file.

For example, to build a site for every repo in `/srv/git`:

```
wit -O alice -o /var/www/git /srv/git/*.git
cd /usr/local/share/doc/wit && cp -r style.css favicon.ico fonts /var/www/git/
```

See `man wit` for the details.

### Stylesheet, favicon and fonts

Copy `style.css`, `favicon.ico` and the `fonts/` dir into the site dir and copy them again after changing them or updating wit.

### Rebuilding on every push

Copy `contrib/post-receive` into each bare repo's `hooks/` dir. git runs the hook inside the pushed repo, so `-u .` rebuilds only that repo plus any repo that has no pages yet.

### Releases

Put a tag's files in the bare repo's `releases/<tag>/` directory and push it so the site is rebuilt with the new release.

```sh
ssh user@server mkdir -p <repo>/releases/v1.2
scp foo-linux-x86_64 foo-linux-aarch64 user@server:<repo>/releases/v1.2/
git push origin v1.2
```

wit hardlinks the files into the site, at `<repo>/releases/<tag>/`, so keep the repos and the site on one filesystem, otherwise it copies them on every rebuild.

## Credits

This project was heavily inspired by [stagit](https://codemadness.org/git/stagit/log.html), which I was hosting before making wit, and also [srcdump.net](https://srcdump.net/).

## AI disclousure

This project was started initially without AI, but eventually I realized I was spending too much time on it. I used Claude to do a lot of it, mostly UI stuff (I'm not a fan of UI stuff) and more advanced features.

## Licenses

- Icons: [Phosphor Icons](https://github.com/phosphor-icons/core), licensed under [MIT License](https://github.com/phosphor-icons/core/blob/main/LICENSE).
- Font: [Recursive](https://github.com/arrowtype/recursive), licensed under the SIL Open Font License 1.1.
- Math font: subset of [New Computer Modern](https://git.gnu.org.ua/newcm.git/about/) Math, modified by [math-core-fonts](https://github.com/tmke8/math-core-fonts), licensed under the GUST Font License.
- CSS fixes for math: [math-core](https://github.com/tmke8/math-core), [MIT License](https://github.com/tmke8/math-core/blob/main/LICENSE).
