//! Reads the team's sprint issues and story points from a company-hosted Jira.
//! Only ever sends GET requests.

use crate::gitlab;
use crate::model::Member;
use chrono::{DateTime, NaiveDate};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ureq::Agent;

/// Kept out of the task database, so backing that up does not copy the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Without a trailing slash.
    pub url: String,
    pub token: String,
}

/// Normally `~/.config/daytodo/jira.json` on Linux.
pub fn default_path() -> Option<PathBuf> {
    Some(crate::paths::config()?.join("jira.json"))
}

impl Config {
    /// `Ok(None)` when Jira has not been connected.
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        gitlab::load(path)
    }

    /// Writes a file that only the current user can read.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        gitlab::save(self, path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sprint {
    pub id: i64,
    pub name: String,
    pub active: bool,
    pub start: Option<NaiveDate>,
    /// When it was completed, or is planned to end.
    pub end: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub member: i64,
    /// Such as "AB-101".
    pub key: String,
    pub title: String,
    pub url: String,
    pub status: String,
    pub done: bool,
    /// `None` when it has not been estimated.
    pub points: Option<f64>,
    /// Every started sprint it has been in.
    pub sprints: Vec<Sprint>,
    /// It is planned for a sprint that has not started.
    pub planned: bool,
}

impl Issue {
    /// Left unfinished in this sprint and moved to a later one.
    pub fn carried_over(&self, sprint: &Sprint) -> bool {
        !sprint.active
            && (self.planned
                || self
                    .sprints
                    .iter()
                    .any(|s| s.id != sprint.id && (s.active || s.start > sprint.start)))
    }

    pub fn done_in(&self, sprint: &Sprint) -> bool {
        self.done && !self.carried_over(sprint)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Points {
    pub done: f64,
    pub total: f64,
    /// Issues without an estimate.
    pub missing: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fetched {
    pub issues: Vec<Issue>,
    /// Name in Jira by member, or why none was found.
    pub accounts: HashMap<i64, Result<String, String>>,
}

/// Finished sprints to offer next to the active ones.
const PAST_SPRINTS: usize = 3;

impl Fetched {
    /// The member's active sprints, then the latest finished ones.
    pub fn sprints(&self, member: i64) -> Vec<&Sprint> {
        let mut found: Vec<&Sprint> = Vec::new();
        for issue in self.issues.iter().filter(|i| i.member == member) {
            for sprint in &issue.sprints {
                if !found.iter().any(|s| s.id == sprint.id) {
                    found.push(sprint);
                }
            }
        }
        found.sort_by_key(|s| std::cmp::Reverse((s.active, s.start, s.id)));
        let active = found.iter().filter(|s| s.active).count();
        found.truncate(active + PAST_SPRINTS);
        found
    }

    pub fn issues_in(&self, member: i64, sprint: i64) -> impl Iterator<Item = &Issue> {
        self.issues
            .iter()
            .filter(move |i| i.member == member && i.sprints.iter().any(|s| s.id == sprint))
    }

    pub fn points(&self, member: i64, sprint: &Sprint) -> Points {
        let mut sum = Points::default();
        for issue in self.issues_in(member, sprint.id) {
            let points = issue.points.unwrap_or_default();
            sum.total += points;
            if issue.done_in(sprint) {
                sum.done += points;
            }
            sum.missing += usize::from(issue.points.is_none());
        }
        sum
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    name: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    email_address: String,
}

#[derive(Deserialize)]
struct Field {
    id: String,
    name: String,
    schema: Option<Schema>,
}

#[derive(Deserialize)]
struct Schema {
    custom: Option<String>,
}

#[derive(Deserialize)]
struct Found {
    total: usize,
    issues: Vec<Raw>,
}

#[derive(Deserialize)]
struct Raw {
    key: String,
    /// Custom fields have a different name on every server.
    fields: HashMap<String, Value>,
}

struct Client<'a> {
    agent: Agent,
    config: &'a Config,
}

impl Client<'_> {
    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, String> {
        let mut request = self
            .agent
            .get(format!("{}/rest/api/2/{path}", self.config.url))
            .header("Authorization", format!("Bearer {}", self.config.token));
        for (key, value) in query {
            request = request.query(*key, *value);
        }
        let mut response = request
            .call()
            .map_err(|e| format!("Could not reach Jira: {e}"))?;
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .read_json()
                .map_err(|_| "The answer did not look like Jira. Check the address.".to_owned()),
            401 => Err("Jira did not accept the access token. It may be wrong or expired.".into()),
            403 => {
                Err("Jira refused the request. Your account may not be allowed to see this.".into())
            }
            300..=399 => Err(
                "Jira redirected the request. Check the address, including http or https.".into(),
            ),
            404 => Err("No Jira was found at this address.".into()),
            code => Err(format!("Jira answered with error {code}.")),
        }
    }

    /// Outer errors are the server's; inner ones say why nobody matched.
    fn account(&self, member: &Member) -> Result<Result<User, String>, String> {
        let contact = member.contact.trim().trim_start_matches('@').to_lowercase();
        if !contact.is_empty() {
            let users = self.users(&contact)?;
            // The search also matches the start of other people's names.
            if let Some(user) = users.into_iter().find(|u| {
                u.name.to_lowercase() == contact || u.email_address.to_lowercase() == contact
            }) {
                return Ok(Ok(user));
            }
        }
        let name = member.name.trim();
        let mut same = self.users(name)?;
        same.retain(|u| u.display_name.to_lowercase() == name.to_lowercase());
        Ok(match same.len() {
            1 => Ok(same.remove(0)),
            _ => Err(format!(
                "Jira could not match {name}. Enter the email they use in Jira, or their full name."
            )),
        })
    }

    fn users(&self, search: &str) -> Result<Vec<User>, String> {
        self.get("user/search", &[("username", search), ("maxResults", "50")])
    }

    fn search(&self, jql: &str, fields: &str) -> Result<Vec<Raw>, String> {
        let mut all = Vec::new();
        // shortcut: 5000 issues at most, narrow the search if a team has more.
        for _ in 0..50 {
            let found: Found = self.get(
                "search",
                &[
                    ("jql", jql),
                    ("fields", fields),
                    ("maxResults", "100"),
                    ("startAt", &all.len().to_string()),
                ],
            )?;
            let last = found.issues.is_empty();
            all.extend(found.issues);
            if last || all.len() >= found.total {
                return Ok(all);
            }
        }
        Err("Jira has too many sprint issues for this team to add up.".into())
    }
}

/// Blocking. Finds what each member has in active and recent sprints.
pub fn fetch(config: &Config, members: &[Member]) -> Result<Fetched, String> {
    let client = Client {
        agent: gitlab::agent(),
        config,
    };
    // Also proves the token works before anything else is asked.
    let _: User = client.get("myself", &[])?;

    let mut fetched = Fetched::default();
    let mut owners: HashMap<String, i64> = HashMap::new();
    for member in members {
        let account = client.account(member)?;
        if let Ok(user) = &account {
            owners.insert(user.name.clone(), member.id);
        }
        fetched
            .accounts
            .insert(member.id, account.map(|user| user.display_name));
    }
    if owners.is_empty() {
        return Ok(fetched);
    }

    let fields: Vec<Field> = client.get("field", &[])?;
    let sprint = fields
        .iter()
        .find(|f| {
            let custom = f.schema.as_ref().and_then(|s| s.custom.as_deref());
            custom == Some("com.pyxis.greenhopper.jira:gh-sprint")
        })
        .ok_or("This Jira has no sprints that you can see.")?;
    let points: Vec<&str> = fields
        .iter()
        .filter(|f| {
            ["story points", "story point estimate"].contains(&&*f.name.trim().to_lowercase())
        })
        .map(|f| &*f.id)
        .collect();
    if points.is_empty() {
        return Err("This Jira has no Story Points field that you can see.".into());
    }

    let people: Vec<_> = owners.keys().map(|name| quoted(name)).collect();
    // Anything finished in a recent sprint was changed during it.
    let jql = format!(
        "assignee in ({}) AND (sprint in openSprints() OR (sprint in closedSprints() AND updated >= -90d)) ORDER BY key",
        people.join(", ")
    );
    let wanted = format!("summary,status,assignee,{},{}", sprint.id, points.join(","));
    for raw in client.search(&jql, &wanted)? {
        let field = |name: &str| raw.fields.get(name).unwrap_or(&Value::Null);
        let Some(&member) = field("assignee")["name"]
            .as_str()
            .and_then(|n| owners.get(n))
        else {
            continue;
        };
        let all: Vec<(Sprint, bool)> = field(&sprint.id)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(read_sprint)
            .collect();
        let status = field("status");
        fetched.issues.push(Issue {
            member,
            url: format!("{}/browse/{}", config.url, raw.key),
            title: field("summary").as_str().unwrap_or_default().to_owned(),
            status: status["name"].as_str().unwrap_or_default().to_owned(),
            done: status["statusCategory"]["key"] == "done",
            points: points.iter().find_map(|id| field(id).as_f64()),
            planned: all.iter().any(|(_, future)| *future),
            sprints: all
                .into_iter()
                .filter_map(|(sprint, future)| (!future).then_some(sprint))
                .collect(),
            key: raw.key,
        });
    }
    Ok(fetched)
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A sprint, and whether it has yet to start. Jira 9 sends text such as
/// `com.atlassian...Sprint@1f[id=5,state=ACTIVE,name=Sprint 5,startDate=...]`.
fn read_sprint(value: &Value) -> Option<(Sprint, bool)> {
    let mut facts: HashMap<String, String> = HashMap::new();
    if let Some(object) = value.as_object() {
        for (key, value) in object {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            facts.insert(key.clone(), value);
        }
    } else {
        let text = value.as_str()?;
        let inside = text.split_once('[')?.1;
        let inside = inside.strip_suffix(']').unwrap_or(inside);
        let mut last = String::new();
        for part in inside.split(',') {
            match part.split_once('=') {
                Some((key, value))
                    if key.chars().all(|c| c.is_ascii_alphabetic()) && !facts.contains_key(key) =>
                {
                    last = key.to_owned();
                    facts.insert(last.clone(), value.to_owned());
                }
                // A comma inside a name or goal.
                _ => {
                    if let Some(value) = facts.get_mut(&last) {
                        value.push(',');
                        value.push_str(part);
                    }
                }
            }
        }
    }
    let day = |key: &str| facts.get(key).and_then(|text| date(text));
    let state = facts.get("state")?.to_lowercase();
    let sprint = Sprint {
        id: facts.get("id")?.parse().ok()?,
        name: facts.get("name")?.clone(),
        active: state == "active",
        start: day("startDate"),
        end: day("completeDate").or_else(|| day("endDate")),
    };
    Some((sprint, state == "future"))
}

fn date(text: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(text)
        .or_else(|_| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::gitlab::tests::server;

    pub fn sample(path: &str) -> (u16, String) {
        let sprint = |id: i64, state: &str, name: &str, start: &str, end: &str| {
            format!(
                "\"com.atlassian.greenhopper.service.sprint.Sprint@1f[id={id},rapidViewId=2,\
                 state={state},name={name},startDate={start}T12:00:00.000Z,\
                 endDate={end}T12:00:00.000Z,completeDate=<null>,sequence={id},goal=Ship it, fast]\""
            )
        };
        let old = sprint(4, "CLOSED", "Sprint 4, web", "2026-11-30", "2026-12-11");
        let now = sprint(5, "ACTIVE", "Sprint 5", "2026-12-14", "2026-12-25");
        let issue =
            |key: &str, title: &str, who: &str, status: &str, points: &str, sprints: &str| {
                let category = if status == "Done" {
                    "done"
                } else {
                    "indeterminate"
                };
                format!(
                    r#"{{"key":"{key}","fields":{{"summary":"{title}","assignee":{{"name":"{who}"}},
                "status":{{"name":"{status}","statusCategory":{{"key":"{category}"}}}},
                "customfield_1":[{sprints}],"customfield_2":{points}}}}}"#
                )
            };
        let body = match path {
            "/rest/api/2/myself" => r#"{"name":"me"}"#.into(),
            "/rest/api/2/field" => r#"[
                {"id":"summary","name":"Summary"},
                {"id":"customfield_1","name":"Sprint","schema":{"custom":"com.pyxis.greenhopper.jira:gh-sprint"}},
                {"id":"customfield_2","name":"Story Points","schema":{"custom":"com.atlassian.jira.plugin.system.customfieldtypes:float"}}]"#
                .into(),
            p if p.contains("user/search?username=maya") => {
                r#"[{"name":"maya2","displayName":"Maya Other","emailAddress":"maya@example.com.au"},
                {"name":"maya.l","displayName":"Maya Lee","emailAddress":"Maya@example.com"}]"#
                    .into()
            }
            p if p.contains("user/search?username=Asha") => {
                r#"[{"name":"asha","displayName":"Asha K","emailAddress":"hidden"}]"#.into()
            }
            p if p.contains("user/search?") => "[]".into(),
            // Two pages.
            p if p.contains("/search?") && p.contains("startAt=0") => format!(
                r#"{{"total":4,"issues":[{},{}]}}"#,
                issue("AB-1", "Login form", "maya.l", "Done", "5.0", &format!("{old},{now}")),
                issue("AB-2", "Cart total", "maya.l", "In Progress", "2.5", &now),
            ),
            p if p.contains("/search?") => format!(
                r#"{{"total":4,"issues":[{},{}]}}"#,
                issue("AB-3", "Not estimated", "maya.l", "To Do", "null", &now),
                issue("AB-4", "Finished before", "maya.l", "Done", "3.0", &old),
            ),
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
        }
    }

    #[test]
    fn adds_up_points_by_sprint() {
        let (url, seen) = server(sample);
        let members = [
            member(1, "Maya", "maya@example.com"),
            member(2, "Asha K", ""),
            member(3, "Nobody", "nobody@example.com"),
        ];
        let fetched = fetch(&config(url.clone(), "secret"), &members).unwrap();
        assert_eq!(fetched.accounts[&1], Ok("Maya Lee".into()));
        assert_eq!(fetched.accounts[&2], Ok("Asha K".into()), "by full name");
        assert!(fetched.accounts[&3].is_err());

        let sprints = fetched.sprints(1);
        let names: Vec<_> = sprints.iter().map(|s| (&*s.name, s.active)).collect();
        assert_eq!(names, [("Sprint 5", true), ("Sprint 4, web", false)]);
        assert_eq!(sprints[0].end.unwrap().to_string(), "2026-12-25");
        let now = fetched.points(1, sprints[0]);
        assert_eq!((now.done, now.total, now.missing), (5.0, 7.5, 1));
        // AB-1 was only finished in the sprint after this one.
        let old = fetched.points(1, sprints[1]);
        assert_eq!((old.done, old.total, old.missing), (3.0, 8.0, 0));
        assert_eq!(fetched.issues[0].url, format!("{url}/browse/AB-1"));
        assert!(fetched.sprints(2).is_empty());

        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|r| r.starts_with("GET ")));
        assert_eq!(seen.iter().filter(|r| r.contains("/2/search?")).count(), 2);
    }

    #[test]
    fn failures_say_what_to_fix() {
        let (url, _) = server(sample);
        let error = fetch(&config(url, "wrong"), &[]).unwrap_err();
        assert!(error.contains("token"), "{error}");
        let (url, seen) = server(|_| (302, String::new()));
        let error = fetch(&config(url, "secret"), &[]).unwrap_err();
        assert!(error.contains("redirected"), "{error}");
        assert_eq!(
            seen.lock().unwrap().len(),
            1,
            "the redirect is not followed"
        );
    }

    #[test]
    fn newer_servers_send_sprints_as_objects() {
        let value = serde_json::json!({"id": 7, "name": "Next", "state": "future"});
        let (sprint, future) = read_sprint(&value).unwrap();
        assert!(future && !sprint.active);
        assert_eq!((sprint.id, &*sprint.name, sprint.start), (7, "Next", None));
    }

    #[test]
    fn names_cannot_change_the_query() {
        assert_eq!(quoted(r#"a") OR ("b\"#), r#""a\") OR (\"b\\""#);
    }
}
