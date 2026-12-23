//! Reads the team's merge requests that the user reviews from a GitLab server.
//! Only ever sends GET requests.

use crate::model::Member;
use chrono::{DateTime, Local, NaiveDate};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

/// Kept out of the task database, so backing that up does not copy the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Without a trailing slash.
    pub url: String,
    pub token: String,
    /// How merge requests are sorted.
    #[serde(default)]
    pub newest_first: bool,
}

/// Normally `~/.config/daytodo/gitlab.json` on Linux.
pub fn default_path() -> Option<PathBuf> {
    Some(crate::paths::config()?.join("gitlab.json"))
}

impl Config {
    /// `Ok(None)` when GitLab has not been connected.
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        load(path)
    }

    /// Writes a file that only the current user can read.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        save(self, path)
    }
}

/// Reads a connection file; `Ok(None)` when there is none.
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes a connection file that only the current user can read.
pub fn save(config: &impl Serialize, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A fresh file gets its permissions before the token goes in, and the
    // rename means a crash never leaves half a file.
    let draft = path.with_extension("json.new");
    match std::fs::remove_file(&draft) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&draft)?;
    file.write_all(&serde_json::to_vec(config)?)?;
    file.sync_all()?;
    std::fs::rename(draft, path)
}

/// Accepts "gitlab.example.com" or a full address, including a sub-path.
pub fn clean_url(input: &str) -> Option<String> {
    let input = input.trim();
    let url = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = url.trim_end_matches('/');
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let valid =
        !host.is_empty() && !host.contains(|c: char| c.is_whitespace() || "@?#".contains(c));
    valid.then(|| url.to_owned())
}

/// A web page to open later. Unlike a server's address it may have a query or
/// a fragment, which links to one sheet of a spreadsheet do.
pub fn web_link(input: &str) -> Option<String> {
    let input = input.trim();
    let url = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let valid = !rest.is_empty()
        && !rest.starts_with('/')
        && !rest.contains(|c: char| c.is_whitespace() || c.is_control());
    valid.then_some(url)
}

/// An open merge request by someone on the team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub member: i64,
    pub title: String,
    /// Such as "group/project!12".
    pub reference: String,
    pub url: String,
    pub draft: bool,
    pub opened: DateTime<Local>,
    /// When the review was requested, or failing that when it was opened.
    pub since: NaiveDate,
    /// What the user said, once they have reviewed it.
    pub verdict: Option<&'static str>,
    pub pipeline_failed: bool,
    /// Comment threads, from anyone, that are still open.
    pub unresolved: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetched {
    /// Those that need the user's review, oldest first.
    pub reviews: Vec<Review>,
    /// Those the user has reviewed and the developer has to act on.
    pub waiting: Vec<Review>,
    /// Their other open ones, or `None` if those were not asked for.
    pub others: Option<Vec<Review>>,
    /// GitLab username by member, or why none was found.
    pub accounts: HashMap<i64, Result<String, String>>,
}

#[derive(Deserialize)]
struct User {
    id: i64,
    username: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct MergeRequest {
    iid: i64,
    project_id: i64,
    title: String,
    web_url: String,
    author: User,
    created_at: String,
    #[serde(default)]
    draft: bool,
    references: Option<References>,
}

#[derive(Deserialize)]
struct References {
    full: String,
}

#[derive(Deserialize)]
struct Reviewer {
    user: User,
    state: String,
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct Details {
    head_pipeline: Option<Pipeline>,
}

#[derive(Deserialize)]
struct Pipeline {
    status: String,
}

#[derive(Deserialize)]
struct Discussion {
    notes: Vec<Comment>,
}

#[derive(Deserialize)]
struct Comment {
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
}

enum Failure {
    /// The server answered with this status.
    Status(u16),
    Other(String),
}

impl From<Failure> for String {
    fn from(failure: Failure) -> String {
        match failure {
            Failure::Status(401) => {
                "GitLab did not accept the access token. It may be wrong or expired.".into()
            }
            Failure::Status(403) => "The access token needs the read_api scope.".into(),
            Failure::Status(300..=399) => {
                "GitLab redirected the request. Check the address, including http or https.".into()
            }
            Failure::Status(404) => "No GitLab was found at this address.".into(),
            Failure::Status(code) => format!("GitLab answered with error {code}."),
            Failure::Other(message) => message,
        }
    }
}

impl MergeRequest {
    fn path(&self) -> String {
        format!("projects/{}/merge_requests/{}", self.project_id, self.iid)
    }
}

const APPROVED: &str = "You approved";

/// A project may hide its pipelines or comments. That must not hide the merge
/// request as well, so it counts as nothing to report.
fn allowed<T>(answer: Result<T, Failure>) -> Result<Option<T>, Failure> {
    match answer {
        Ok(value) => Ok(Some(value)),
        Err(Failure::Status(403 | 404)) => Ok(None),
        Err(failure) => Err(failure),
    }
}

struct Client<'a> {
    agent: Agent,
    config: &'a Config,
}

impl Client<'_> {
    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, Failure> {
        let mut request = self
            .agent
            .get(format!("{}/api/v4/{path}", self.config.url))
            .header("PRIVATE-TOKEN", &self.config.token);
        for (key, value) in query {
            request = request.query(*key, *value);
        }
        let mut response = request
            .call()
            .map_err(|e| Failure::Other(format!("Could not reach GitLab: {e}")))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(Failure::Status(status));
        }
        response.body_mut().read_json().map_err(|_| {
            Failure::Other("The answer did not look like GitLab. Check the address.".into())
        })
    }

    fn account(&self, member: &Member) -> Result<User, String> {
        let contact = member.contact.trim();
        if let Some(local) = contact
            .split_once('@')
            .map(|(local, _)| local)
            .filter(|local| !local.is_empty())
        {
            let mut found: Vec<User> = self.get("users", &[("search", contact)])?;
            if found.len() == 1 {
                return Ok(found.remove(0));
            }
            // GitLab hides most addresses. Company usernames often match the
            // address, but only trust that when the person's name agrees too.
            let first_name = member.name.split_whitespace().next().unwrap_or_default();
            if let Some(user) = self.username(local)?
                && user
                    .name
                    .split_whitespace()
                    .any(|part| part.to_lowercase() == first_name.to_lowercase())
            {
                return Ok(user);
            }
            return Err(
                "GitLab does not show who has this email. Enter their GitLab username instead."
                    .into(),
            );
        }
        let username = contact.trim_start_matches('@');
        self.username(username)?
            .ok_or_else(|| format!("GitLab has no user called {username}."))
    }

    fn username(&self, username: &str) -> Result<Option<User>, Failure> {
        let users: Vec<User> = self.get("users", &[("username", username)])?;
        Ok(users.into_iter().next())
    }

    /// What `me` said, if they have reviewed, and when the review was requested.
    fn my_review(
        &self,
        mr: &MergeRequest,
        me: i64,
    ) -> Result<(Option<&'static str>, String), Failure> {
        let path = format!("{}/reviewers", mr.path());
        let reviewers: Vec<Reviewer> = match self.get(&path, &[]) {
            Ok(reviewers) => reviewers,
            // Older servers cannot say, so show it rather than hide it.
            Err(Failure::Status(404)) => return Ok((None, mr.created_at.clone())),
            Err(failure) => return Err(failure),
        };
        Ok(match reviewers.into_iter().find(|r| r.user.id == me) {
            Some(r) => (
                match &*r.state {
                    "approved" => Some(APPROVED),
                    "reviewed" => Some("You reviewed"),
                    "requested_changes" => Some("You requested changes"),
                    _ => None,
                },
                r.created_at.unwrap_or_else(|| mr.created_at.clone()),
            ),
            None => (None, mr.created_at.clone()),
        })
    }

    /// Open merge requests with this `reviewer_id` or `author_id`.
    fn open_requests(&self, role: &str, user: i64) -> Result<Vec<MergeRequest>, Failure> {
        let user = user.to_string();
        let mut all = Vec::new();
        for page in 1..=10 {
            let found: Vec<MergeRequest> = self.get(
                "merge_requests",
                &[
                    ("scope", "all"),
                    ("state", "opened"),
                    (role, &user),
                    ("per_page", "100"),
                    ("page", &page.to_string()),
                ],
            )?;
            let last = found.len() < 100;
            all.extend(found);
            if last {
                break;
            }
        }
        Ok(all)
    }

    fn review(
        &self,
        mr: MergeRequest,
        member: i64,
        verdict: Option<&'static str>,
        since: &str,
        details: bool,
    ) -> Result<Review, Failure> {
        Ok(Review {
            member,
            verdict,
            pipeline_failed: details && self.pipeline_failed(&mr)?,
            unresolved: if details { self.unresolved(&mr)? } else { 0 },
            opened: local_time(&mr.created_at),
            since: local_time(since).date_naive(),
            reference: mr
                .references
                .map_or_else(|| format!("!{}", mr.iid), |r| r.full),
            title: mr.title,
            url: mr.web_url,
            draft: mr.draft,
        })
    }

    /// Whether the latest pipeline failed.
    fn pipeline_failed(&self, mr: &MergeRequest) -> Result<bool, Failure> {
        let details: Option<Details> = allowed(self.get(&mr.path(), &[]))?;
        Ok(details
            .and_then(|d| d.head_pipeline)
            .is_some_and(|p| p.status == "failed"))
    }

    /// How many comment threads are still open.
    fn unresolved(&self, mr: &MergeRequest) -> Result<usize, Failure> {
        let path = format!("{}/discussions", mr.path());
        let mut open = 0;
        for page in 1..=10 {
            let query = [("per_page", "100"), ("page", &page.to_string())];
            let found: Vec<Discussion> = allowed(self.get(&path, &query))?.unwrap_or_default();
            open += found
                .iter()
                .filter(|d| d.notes.iter().any(|n| n.resolvable && !n.resolved))
                .count();
            if found.len() < 100 {
                break;
            }
        }
        Ok(open)
    }
}

/// How much to ask GitLab for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Only what still needs the user's review, without pipelines and comments,
    /// which take two more requests for each merge request.
    New,
    /// Everything the user reviews.
    Mine,
    /// Every open merge request of the team.
    All,
}

/// For requests that carry a token.
pub fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        // Following a redirect could hand the token to another server.
        .max_redirects(0)
        // Company servers often use certificates installed on the computer.
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

/// Blocking. Finds each member's open merge requests that the owner of the
/// token reviews, and with `Scope::All` their other open ones as well.
pub fn fetch(config: &Config, members: &[Member], scope: Scope) -> Result<Fetched, String> {
    let client = Client {
        agent: agent(),
        config,
    };
    let me: User = client.get("user", &[])?;

    let mut fetched = Fetched::default();
    let mut others = Vec::new();
    let mut authors: HashMap<i64, i64> = HashMap::new();
    for member in members.iter().filter(|m| !m.contact.trim().is_empty()) {
        let account = client.account(member);
        if let Ok(user) = &account {
            authors.insert(user.id, member.id);
        }
        fetched
            .accounts
            .insert(member.id, account.map(|user| user.username));
    }
    if authors.is_empty() {
        return Ok(fetched);
    }

    let details = scope != Scope::New;
    let mut mine = HashSet::new();
    for mr in client.open_requests("reviewer_id", me.id)? {
        let Some(&member) = authors.get(&mr.author.id) else {
            continue;
        };
        mine.insert((mr.project_id, mr.iid));
        let (verdict, since) = client.my_review(&mr, me.id)?;
        if verdict.is_some() && !details {
            continue;
        }
        let review = client.review(mr, member, verdict, &since, details)?;
        if verdict.is_none() {
            fetched.reviews.push(review);
        } else if verdict != Some(APPROVED) || review.pipeline_failed || review.unresolved > 0 {
            fetched.waiting.push(review);
        } else if scope == Scope::All {
            // Approved with nothing to fix is not waiting for changes.
            others.push(review);
        }
    }
    if scope == Scope::All {
        for (&author, &member) in &authors {
            for mr in client.open_requests("author_id", author)? {
                if !mine.contains(&(mr.project_id, mr.iid)) {
                    let since = mr.created_at.clone();
                    others.push(client.review(mr, member, None, &since, true)?);
                }
            }
        }
        others.sort_by_key(|r| r.opened);
        fetched.others = Some(others);
    }
    fetched.reviews.sort_by_key(|r| r.opened);
    fetched.waiting.sort_by_key(|r| r.opened);
    Ok(fetched)
}

fn local_time(timestamp: &str) -> DateTime<Local> {
    DateTime::parse_from_rfc3339(timestamp)
        .map_or_else(|_| Local::now(), |t| t.with_timezone(&Local))
}

/// Opens a page in the default browser.
pub fn open(url: &str) -> std::io::Result<()> {
    // The address came from the server; never pass on anything but a web page.
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(std::io::Error::other("not a web address"));
    }
    #[cfg(windows)]
    let (program, first) = ("rundll32", Some("url.dll,FileProtocolHandler"));
    #[cfg(target_os = "macos")]
    let (program, first) = ("open", None::<&str>);
    #[cfg(not(any(windows, target_os = "macos")))]
    let (program, first) = ("xdg-open", None::<&str>);
    let mut child = std::process::Command::new(program)
        .args(first)
        .arg(url)
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A pretend GitLab or Jira. Returns its address and the request lines it saw.
    pub fn server(
        answer: impl Fn(&str) -> (u16, String) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request = lines.next().unwrap().unwrap();
                let headers: Vec<String> = lines
                    .map(|l| l.unwrap())
                    .take_while(|l| !l.is_empty())
                    .collect();
                let allowed = headers.iter().any(|h| {
                    h.eq_ignore_ascii_case("private-token: secret")
                        || h.eq_ignore_ascii_case("authorization: bearer secret")
                });
                let path = request.split(' ').nth(1).unwrap().to_owned();
                let (status, body) = if allowed {
                    answer(&path)
                } else {
                    (401, "{}".into())
                };
                log.lock().unwrap().push(request);
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nLocation: /elsewhere\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (url, seen)
    }

    pub fn sample(path: &str) -> (u16, String) {
        let mr = |iid: usize, author, title: &str| {
            format!(
                r#"{{"iid":{iid},"project_id":7,"title":"{title}","draft":false,
                "web_url":"https://gitlab.example.com/web/app/-/merge_requests/{iid}",
                "author":{{"id":{author},"username":"x"}},
                "created_at":"2026-12-{:02}T12:00:00Z",
                "references":{{"full":"web/app!{iid}"}}}}"#,
                // Numbers do not follow dates, so sorting has work to do.
                [8, 9, 18, 11, 10, 7, 6][iid - 1]
            )
        };
        let reviewer = |state: &str, at: &str| {
            format!(
                r#"[{{"user":{{"id":99,"username":"other"}},"state":"approved","created_at":null}},
                {{"user":{{"id":1,"username":"me"}},"state":"{state}","created_at":"{at}"}}]"#
            )
        };
        let body = match path {
            "/api/v4/user" => r#"{"id":1,"username":"me","name":"Me"}"#.into(),
            // This address is public; the others are hidden.
            p if p.contains("users?search=asha") => {
                r#"[{"id":11,"username":"asha.k","name":"Asha K"}]"#.into()
            }
            p if p.contains("users?search=") => "[]".into(),
            "/api/v4/users?username=maya" => {
                r#"[{"id":10,"username":"maya","name":"Maya Lee"}]"#.into()
            }
            "/api/v4/users?username=dev" => {
                r#"[{"id":12,"username":"dev","name":"Somebody Else"}]"#.into()
            }
            p if p.contains("users?username=") => "[]".into(),
            p if p.contains("author_id=10&") => format!(
                "[{},{},{}]",
                mr(1, 10, "Login validation"),
                mr(2, 10, "Already approved"),
                mr(7, 10, "Somebody else reviews this")
            ),
            p if p.contains("author_id=") => "[]".into(),
            p if p.starts_with("/api/v4/merge_requests?") => format!(
                "[{},{},{},{},{},{}]",
                mr(1, 10, "Login validation"),
                mr(2, 10, "Already approved"),
                mr(3, 11, "Order history"),
                mr(4, 55, "Not a mentee"),
                mr(5, 11, "From an older server"),
                mr(6, 10, "Needs another look")
            ),
            p if p.ends_with("/1/reviewers") => reviewer("unreviewed", "2026-12-17T12:00:00Z"),
            p if p.ends_with("/2/reviewers") => reviewer("approved", "2026-12-11T12:00:00Z"),
            p if p.ends_with("/3/reviewers") => reviewer("unreviewed", "2026-12-19T12:00:00Z"),
            p if p.ends_with("/6/reviewers") => {
                reviewer("requested_changes", "2026-12-12T12:00:00Z")
            }
            p if p.ends_with("/merge_requests/1") => {
                r#"{"head_pipeline":{"status":"failed"}}"#.into()
            }
            p if p.ends_with("/merge_requests/6") => r#"{"head_pipeline":null}"#.into(),
            // One open thread, one resolved, and a plain comment.
            p if p.contains("/6/discussions?") => r#"[
                {"notes":[{"resolvable":true,"resolved":false},{"resolvable":true,"resolved":false}]},
                {"notes":[{"resolvable":true,"resolved":true}]},
                {"notes":[{"resolvable":false}]}]"#
                .into(),
            _ => return (404, "{}".into()),
        };
        (200, body)
    }

    fn member(id: i64, name: &str, contact: &str) -> Member {
        Member {
            id,
            name: name.into(),
            contact: contact.into(),
            timesheet: String::new(),
        }
    }

    fn config(url: String, token: &str) -> Config {
        Config {
            url,
            token: token.into(),
            newest_first: false,
        }
    }

    #[test]
    fn finds_only_mentees_requests_that_still_need_me() {
        let (url, seen) = server(sample);
        let members = [
            member(1, "Maya", "maya@example.com"),
            member(2, "Asha", "asha@example.com"),
            member(3, "Dev", "dev@example.com"),
            member(4, "Nobody", "@nobody"),
            member(5, "No contact", ""),
        ];
        let fetched = fetch(&config(url, "secret"), &members, Scope::Mine).unwrap();

        let found: Vec<_> = fetched
            .reviews
            .iter()
            .map(|r| (r.member, r.title.as_str(), r.since.to_string()))
            .collect();
        assert_eq!(
            found,
            [
                (1, "Login validation", "2026-12-17".into()),
                (2, "From an older server", "2026-12-10".into()),
                (2, "Order history", "2026-12-19".into()),
            ]
        );
        assert_eq!(fetched.reviews[0].reference, "web/app!1");
        assert!(fetched.reviews[0].pipeline_failed);
        assert!(!fetched.reviews[1].pipeline_failed, "hidden from us");

        // Approved without anything left to fix is nobody's to act on.
        assert_eq!(fetched.waiting.len(), 1);
        let waiting = &fetched.waiting[0];
        assert_eq!(
            (waiting.member, &*waiting.title, waiting.unresolved),
            (1, "Needs another look", 1)
        );
        assert_eq!(waiting.verdict, Some("You requested changes"));

        // Same username as the address, but a different person's name.
        assert!(fetched.accounts[&3].is_err());
        assert!(fetched.accounts[&4].is_err());
        assert!(!fetched.accounts.contains_key(&5));
        assert_eq!(fetched.accounts[&1], Ok("maya".into()));

        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|r| r.starts_with("GET ")));
        assert!(
            !seen.iter().any(|r| r.contains("/4/reviewers")),
            "other people's requests are left alone"
        );
        assert!(seen.iter().any(|r| r.contains("reviewer_id=1")));
    }

    #[test]
    fn an_approved_request_with_open_comments_waits_for_the_developer() {
        let (url, _) = server(|path| {
            if path.contains("/2/discussions?") {
                let open = r#"[{"notes":[{"resolvable":true,"resolved":false}]}]"#;
                return (200, open.into());
            }
            sample(path)
        });
        let members = [member(1, "Maya", "maya@example.com")];
        let fetched = fetch(&config(url, "secret"), &members, Scope::Mine).unwrap();
        assert!(
            fetched
                .waiting
                .iter()
                .any(|r| r.title == "Already approved")
        );
    }

    #[test]
    fn all_adds_the_rest_without_repeating_mine() {
        let (url, _) = server(sample);
        let members = [member(1, "Maya", "maya@example.com")];
        let config = config(url, "secret");
        let mine = fetch(&config, &members, Scope::Mine).unwrap();
        assert_eq!(mine.others, None);
        let all = fetch(&config, &members, Scope::All).unwrap();
        assert_eq!((&all.reviews, &all.waiting), (&mine.reviews, &mine.waiting));
        let others = all.others.unwrap();
        let titles: Vec<_> = others.iter().map(|r| (&*r.title, r.verdict)).collect();
        assert_eq!(
            titles,
            [
                ("Somebody else reviews this", None),
                ("Already approved", Some(APPROVED)),
            ]
        );
    }

    #[test]
    fn the_background_check_asks_only_for_what_it_announces() {
        let (url, seen) = server(sample);
        let members = [member(1, "Maya", "maya@example.com")];
        let fetched = fetch(&config(url, "secret"), &members, Scope::New).unwrap();
        assert_eq!((fetched.reviews.len(), fetched.waiting.len()), (1, 0));
        let seen = seen.lock().unwrap();
        assert!(!seen.iter().any(|r| r.contains("/discussions")));
    }

    #[test]
    fn failures_say_what_to_fix() {
        let (url, _) = server(sample);
        let error = fetch(&config(url, "wrong"), &[], Scope::Mine).unwrap_err();
        assert!(error.contains("token"), "{error}");

        let (url, seen) = server(|_| (302, String::new()));
        let error = fetch(&config(url, "secret"), &[], Scope::Mine).unwrap_err();
        assert!(error.contains("redirected"), "{error}");
        assert_eq!(
            seen.lock().unwrap().len(),
            1,
            "the redirect is not followed"
        );

        let (url, _) = server(|_| (200, "<html>".into()));
        let error = fetch(&config(url, "secret"), &[], Scope::Mine).unwrap_err();
        assert!(error.contains("did not look like GitLab"), "{error}");
    }

    #[test]
    fn addresses_are_tidied() {
        let clean = |s| clean_url(s);
        assert_eq!(
            clean(" gitlab.example.com/ ").as_deref(),
            Some("https://gitlab.example.com")
        );
        assert_eq!(
            clean("http://10.0.0.5:8080/git").as_deref(),
            Some("http://10.0.0.5:8080/git")
        );
        for bad in ["", "https://", "ftp://x", "a b", "https://me:pw@host"] {
            assert_eq!(clean(bad), None, "{bad}");
        }
    }

    #[test]
    fn links_keep_their_sheet() {
        let sheet = "https://docs.example.com/d/1/edit?usp=sharing#gid=7";
        assert_eq!(web_link(sheet).as_deref(), Some(sheet));
        assert_eq!(
            web_link(" sheets.example.com/a ").as_deref(),
            Some("https://sheets.example.com/a")
        );
        for bad in ["", "https://", "file:///etc/passwd", "my sheet"] {
            assert_eq!(web_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_connection_saved_before_sorting_existed_still_loads() {
        let old = r#"{"url":"https://x","token":"t"}"#;
        assert!(!serde_json::from_str::<Config>(old).unwrap().newest_first);
    }

    #[test]
    fn the_token_file_is_private() {
        let dir = std::env::temp_dir().join(format!("daytodo-gitlab-{}", std::process::id()));
        let path = dir.join("gitlab.json");
        assert!(Config::load(&path).unwrap().is_none());
        for token in ["first", "second"] {
            config("https://x".into(), token).save(&path).unwrap();
            assert_eq!(Config::load(&path).unwrap().unwrap().token, token);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
