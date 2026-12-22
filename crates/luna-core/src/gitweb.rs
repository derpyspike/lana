//! GIT-21 to 23: the web page of a file or a folder of a repository, on
//! the site its remotes are on (GitHub, GitLab, Bitbucket, and Forgejo or
//! Gitea, which is also what a site not known is taken for).
//!
//! The address of a remote is something the repository says, so nothing of
//! it goes to the browser as it came: only `http` and `https` addresses are
//! made here, from a host checked letter by letter and a path escaped; a
//! user or a password written in it is left out.

/// How a site lays out the addresses of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    GitHub,
    GitLab,
    Bitbucket,
    Forgejo,
}

/// Where a remote is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// `host`, or `host:port` when its ssh is not on 22: what the address
    /// of its web is remembered by.
    pub key: String,
    host: String,
    /// `owner/repository`, with no `.git`.
    repo: String,
    /// The start of its web, when the address itself says it (http) or the
    /// site is a known one.
    web: Option<String>,
}

/// One remote with a web page, as the menu offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebRemote {
    pub name: String,
    pub address: Address,
    /// The branch to show there: the current one if it was ever sent, else
    /// the remote's own. `None`: neither is known, the front page.
    pub branch: Option<String>,
}

/// A host as it may stand in an address: a name, an IPv4 or `[IPv6]`.
fn good_host(host: &str) -> bool {
    match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(v6) => v6.contains(':') && v6.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.')),
        None => !host.is_empty() && !host.starts_with(['-', '.']) && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
    }
}

/// `host[:port]`, both checked.
fn host_port(text: &str) -> Option<(String, Option<u16>)> {
    let split = match text.rfind(':') {
        Some(at) if !text.ends_with(']') => Some((&text[..at], &text[at + 1..])),
        _ => None,
    };
    let (host, port) = match split {
        Some((host, "")) => (host, None),
        Some((host, port)) => (host, Some(port.parse::<u16>().ok()?)),
        None => (text, None),
    };
    good_host(host).then(|| (host.to_ascii_lowercase(), port))
}

/// Every part of a path, escaped; the `/` between them stay.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The sites whose web is where their ssh is.
fn known_site(host: &str) -> Option<(&'static str, &'static str)> {
    match host {
        "github.com" | "ssh.github.com" => Some(("GitHub", "https://github.com")),
        "gitlab.com" | "altssh.gitlab.com" => Some(("GitLab", "https://gitlab.com")),
        "codeberg.org" => Some(("Codeberg", "https://codeberg.org")),
        "bitbucket.org" | "altssh.bitbucket.org" => Some(("Bitbucket", "https://bitbucket.org")),
        _ => None,
    }
}

impl Address {
    /// What a remote's address says: `https://…`, `ssh://…`, `git://…` or
    /// `user@host:path`. `None` for a folder and for what has no web.
    pub fn parse(url: &str) -> Option<Address> {
        let url = url.trim();
        let (scheme, authority, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                let (authority, path) = rest.split_once('/')?;
                (scheme.to_ascii_lowercase(), authority, path)
            }
            None => {
                // `host:path`; `C:\…` and `./a:b` are folders.
                let (authority, path) = url.split_once(':')?;
                if authority.len() < 2 || authority.contains(['/', '\\']) || path.starts_with(':') {
                    return None;
                }
                ("ssh".to_string(), authority, path)
            }
        };
        let authority = authority.rsplit('@').next()?;
        let (host, port) = host_port(authority)?;
        let repo = path.trim_matches('/');
        let repo = repo.strip_suffix(".git").unwrap_or(repo).trim_end_matches('/');
        if repo.is_empty() || repo.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return None;
        }
        let with_port = |usual: u16| port.filter(|p| *p != usual).map_or(host.clone(), |p| format!("{host}:{p}"));
        let (key, web) = match scheme.as_str() {
            "https" => (with_port(443), Some(format!("https://{}", with_port(443)))),
            "http" => (with_port(80), Some(format!("http://{}", with_port(80)))),
            "ssh" | "git+ssh" | "ssh+git" => (with_port(22), None),
            "git" => (with_port(9418), None),
            _ => return None,
        };
        let web = known_site(&host).map(|(_, web)| web.to_string()).or(web);
        Some(Address {
            key,
            host,
            repo: repo.to_string(),
            web,
        })
    }

    /// GIT-22: the web of this site has to be asked for.
    pub fn must_ask(&self) -> bool {
        self.web.is_none()
    }

    /// What the question starts with.
    pub fn suggestion(&self) -> String {
        format!("https://{}", self.host)
    }

    /// «GitHub», or the host.
    pub fn site(&self) -> &str {
        known_site(&self.host).map_or(&self.host, |(name, _)| name)
    }

    fn layout(&self) -> Layout {
        match self.site() {
            "GitHub" => Layout::GitHub,
            "GitLab" => Layout::GitLab,
            "Bitbucket" => Layout::Bitbucket,
            host if host.split('.').any(|p| p == "gitlab") => Layout::GitLab,
            _ => Layout::Forgejo,
        }
    }
}

/// GIT-22: what was typed as the start of a site's web, or `None`: only
/// `http` and `https`, a host, maybe a port and a folder.
pub fn clean_base(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let (scheme, rest) = typed.split_once("://").unwrap_or(("https", typed));
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let (authority, folder) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = host_port(authority)?;
    let port = port.map(|p| format!(":{p}")).unwrap_or_default();
    let folder = folder.trim_matches('/');
    if folder.contains(['?', '#', '%']) {
        return None;
    }
    let folder = if folder.is_empty() { String::new() } else { format!("/{}", escaped(folder)) };
    Some(format!("{scheme}://{host}{port}{folder}"))
}

/// GIT-22: the answers kept in `git/webHosts`, one «key=address» each.
pub fn remembered<'a>(kept: &'a [String], key: &str) -> Option<&'a str> {
    kept.iter().find_map(|line| line.split_once('=').filter(|(k, _)| *k == key).map(|(_, web)| web))
}

pub fn remember(kept: &mut Vec<String>, key: &str, web: &str) {
    kept.retain(|line| line.split_once('=').is_none_or(|(k, _)| k != key));
    kept.push(format!("{key}={web}"));
}

impl WebRemote {
    /// GIT-21: the page of `path` (from the root, with `/`; empty or `.`
    /// is the root) as the site lays it out. `kept` are the answers of
    /// GIT-22; `None`: the site's web is not known yet.
    pub fn url(&self, path: &str, folder: bool, kept: &[String]) -> Option<String> {
        let base = match &self.address.web {
            Some(web) => web.clone(),
            None => clean_base(remembered(kept, &self.address.key)?)?,
        };
        let front = format!("{base}/{}", escaped(&self.address.repo));
        let Some(branch) = &self.branch else { return Some(front) };
        let branch = escaped(branch);
        let view = match (self.address.layout(), folder) {
            (Layout::GitHub, true) => format!("tree/{branch}"),
            (Layout::GitHub, false) => format!("blob/{branch}"),
            (Layout::GitLab, true) => format!("-/tree/{branch}"),
            (Layout::GitLab, false) => format!("-/blob/{branch}"),
            (Layout::Bitbucket, _) => format!("src/{branch}"),
            (Layout::Forgejo, _) => format!("src/branch/{branch}"),
        };
        let path = path.trim_matches('/');
        Some(if path.is_empty() || path == "." {
            format!("{front}/{view}")
        } else {
            format!("{front}/{view}/{}", escaped(path))
        })
    }
}

/// The remotes with a web page, in git's order. `remotes` is what `remote
/// -v` printed; `refs`, `for-each-ref --format=%(refname)%09%(symref)
/// refs/remotes`; `branch` the current one, empty on none.
pub fn web_remotes(remotes: &str, refs: &str, branch: &str) -> Vec<WebRemote> {
    let refs: Vec<(&str, &str)> = refs.lines().map(|l| l.split_once('\t').unwrap_or((l, ""))).collect();
    remotes
        .lines()
        .filter_map(|line| {
            let (name, url) = line.split_once('\t')?;
            let address = Address::parse(url.strip_suffix(" (fetch)")?)?;
            let sent = format!("refs/remotes/{name}/{branch}");
            let head = format!("refs/remotes/{name}/HEAD");
            let shown = if !branch.is_empty() && refs.iter().any(|(r, _)| *r == sent) {
                Some(branch.to_string())
            } else {
                refs.iter()
                    .find(|(r, _)| *r == head)
                    .and_then(|(_, to)| to.strip_prefix(&format!("refs/remotes/{name}/")))
                    .map(String::from)
            };
            Some(WebRemote {
                name: name.to_string(),
                address,
                branch: shown,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(url: &str, branch: Option<&str>) -> WebRemote {
        WebRemote {
            name: "origin".into(),
            address: Address::parse(url).unwrap_or_else(|| panic!("{url}")),
            branch: branch.map(String::from),
        }
    }

    fn page(url: &str, path: &str, folder: bool) -> String {
        remote(url, Some("main")).url(path, folder, &[]).unwrap()
    }

    #[test]
    fn git_21_the_page_on_each_site() {
        let same = "https://github.com/ana/luna/blob/main/src/a.rs";
        for url in [
            "git@github.com:ana/luna.git",
            "https://github.com/ana/luna",
            "https://github.com/ana/luna.git/",
            "ssh://git@github.com/ana/luna.git",
            "ssh://git@ssh.github.com:443/ana/luna.git",
        ] {
            assert_eq!(page(url, "src/a.rs", false), same, "{url}");
        }
        assert_eq!(page("git@github.com:ana/luna.git", "src", true), "https://github.com/ana/luna/tree/main/src");
        assert_eq!(page("git@github.com:ana/luna.git", ".", true), "https://github.com/ana/luna/tree/main");
        assert_eq!(page("git@gitlab.com:g/sub/p.git", "a", false), "https://gitlab.com/g/sub/p/-/blob/main/a");
        assert_eq!(
            page("https://gitlab.example.org/g/p", "d", true),
            "https://gitlab.example.org/g/p/-/tree/main/d"
        );
        assert_eq!(page("git@bitbucket.org:a/b.git", "c", false), "https://bitbucket.org/a/b/src/main/c");
        assert_eq!(page("https://codeberg.org/a/b.git", "c", false), "https://codeberg.org/a/b/src/branch/main/c");
        assert_eq!(page("http://forja.lan:3000/a/b", "c", false), "http://forja.lan:3000/a/b/src/branch/main/c");
        // With no branch known there, its front page.
        assert_eq!(
            remote("git@github.com:ana/luna.git", None).url("a", false, &[]).unwrap(),
            "https://github.com/ana/luna"
        );
    }

    #[test]
    fn git_21_nothing_of_the_address_goes_out_as_it_came() {
        // The user and the password stay here.
        assert_eq!(
            page("https://ana:secreto@forja.org/a/b.git", "c", false),
            "https://forja.org/a/b/src/branch/main/c"
        );
        // Names are escaped; the `/` of a branch is not.
        let r = remote("git@github.com:a/b.git", Some("lana/ñ#1"));
        assert_eq!(
            r.url("á b/50%?.txt", false, &[]).unwrap(),
            "https://github.com/a/b/blob/lana/%C3%B1%231/%C3%A1%20b/50%25%3F.txt"
        );
        for bad in [
            "/srv/git/luna.git",
            "../luna",
            "C:\\git\\luna",
            "file:///srv/git/luna.git",
            "rns://7649a50d/reticulum/lxmf",
            "ext::sh -c id",
            "javascript://github.com/%0aalert(1)",
            "https://github.com",
            "https://-oProxy/a/b",
            "https://bad host/a/b",
            "https://github.com:x/a/b",
            "git@github.com:a/../b",
            "",
        ] {
            assert_eq!(Address::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn git_22_a_site_of_ones_own_is_asked_for_and_remembered() {
        let r = remote("ssh://git@Forja.lan:2222/jenny/luna.git", Some("lana-rs"));
        assert!(r.address.must_ask());
        assert_eq!(r.address.key, "forja.lan:2222");
        assert_eq!(r.address.site(), "forja.lan");
        assert_eq!(r.address.suggestion(), "https://forja.lan");
        assert_eq!(r.url("a", false, &[]), None);
        let mut kept = vec!["otra=https://otra".to_string()];
        remember(&mut kept, &r.address.key, &clean_base(" http://forja.lan:3000/ ").unwrap());
        assert_eq!(r.url("a", false, &kept).unwrap(), "http://forja.lan:3000/jenny/luna/src/branch/lana-rs/a");
        remember(&mut kept, &r.address.key, "https://forja.lan/git");
        assert_eq!(kept, ["otra=https://otra", "forja.lan:2222=https://forja.lan/git"]);
        assert_eq!(r.url("", true, &kept).unwrap(), "https://forja.lan/git/jenny/luna/src/branch/lana-rs");
        assert_eq!(clean_base("forja.lan").as_deref(), Some("https://forja.lan"));
        for bad in ["", "javascript:alert(1)", "file:///etc", "https://", "https://a b", "https://a/?q=1"] {
            assert_eq!(clean_base(bad), None, "{bad}");
        }
        assert!(!remote("git@github.com:a/b", None).address.must_ask());
    }

    #[test]
    fn git_21_the_branch_each_remote_has() {
        let remotes = "github\tgit@github.com:d/lana.git (fetch)\ngithub\tgit@github.com:d/lana.git (push)\n\
                       local\t/srv/lana (fetch)\nlocal\t/srv/lana (push)\n\
                       origin\thttps://github.com/j/luna.git (fetch)\norigin\thttps://github.com/j/luna.git (push)\n\
                       nuevo\tgit@codeberg.org:d/lana.git (fetch)\nnuevo\tgit@codeberg.org:d/lana.git (push)\n";
        let refs = "refs/remotes/github/lana-rs\t\nrefs/remotes/origin/HEAD\trefs/remotes/origin/main\nrefs/remotes/origin/main\t\n";
        let found = web_remotes(remotes, refs, "lana-rs");
        let said: Vec<(&str, Option<&str>)> = found.iter().map(|r| (r.name.as_str(), r.branch.as_deref())).collect();
        assert_eq!(said, [("github", Some("lana-rs")), ("origin", Some("main")), ("nuevo", None)]);
    }
}
