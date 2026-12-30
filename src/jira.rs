//! Reads the team's sprint issues and story points from a company-hosted Jira.
//! Only ever sends GET requests.

use crate::gitlab;
use crate::model::{Member, Status};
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
    /// By ID, or why it could not be read.
    pub tickets: HashMap<String, Result<Ticket, String>>,
}

/// One ticket, asked for by its ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub title: String,
    /// The name of the status in Jira.
    pub status: String,
    /// The closest of our own.
    pub progress: Status,
    /// Addresses of merge requests linked to it.
    pub links: Vec<String>,
}

/// A ticket in an epic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub key: String,
    pub title: String,
    pub progress: Status,
    /// `None` when nobody on the team has it.
    pub member: Option<i64>,
    /// Their name in Jira, empty when nobody has it.
    pub assignee: String,
    pub due: Option<NaiveDate>,
    pub finished: Option<NaiveDate>,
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
    #[serde(default)]
    id: String,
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
        self.find(path, query)?
            .ok_or_else(|| "No Jira was found at this address.".into())
    }

    /// `Ok(None)` when there is nothing there.
    fn find<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<T>, String> {
        self.ask(&format!("/rest/api/2/{path}"), query)
    }

    fn ask<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<T>, String> {
        let mut request = self
            .agent
            .get(format!("{}{path}", self.config.url))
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
                .map(Some)
                .map_err(|_| "The answer did not look like Jira. Check the address.".to_owned()),
            401 => Err("Jira did not accept the access token. It may be wrong or expired.".into()),
            403 => {
                Err("Jira refused the request. Your account may not be allowed to see this.".into())
            }
            300..=399 => Err(
                "Jira redirected the request. Check the address, including http or https.".into(),
            ),
            404 => Ok(None),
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

    /// Outer errors are the server's; the inner one says it was not found.
    fn ticket(&self, id: &str) -> Result<Result<Ticket, String>, String> {
        let path = format!("issue/{id}");
        let Some(raw) = self.find::<Raw>(&path, &[("fields", "summary,status")])? else {
            return Ok(Err(format!("Jira has no {id} that you can see.")));
        };
        // Jira refuses this when links are switched off, so do without.
        let links: Vec<Value> = self
            .find(&format!("{path}/remotelink"), &[])
            .ok()
            .flatten()
            .unwrap_or_default();
        let mut links: Vec<String> = links
            .iter()
            .filter_map(|link| link["object"]["url"].as_str())
            .map(str::to_owned)
            .collect();
        links.extend(self.developed(&raw.id));
        links.retain(|url| url.contains("/merge_requests/"));
        links.sort();
        links.dedup();
        let status = raw.fields.get("status").unwrap_or(&Value::Null);
        let name = status["name"].as_str().unwrap_or_default();
        Ok(Ok(Ticket {
            title: raw
                .fields
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            status: name.to_owned(),
            progress: progress(name, status["statusCategory"]["key"].as_str()),
            links,
        }))
    }

    /// The merge requests in its Development panel. Jira has no documented way
    /// to ask for them, so any failure counts as none.
    fn developed(&self, issue: &str) -> Vec<String> {
        const PANEL: &str = "/rest/dev-status/1.0/issue";
        let ask = |path: &str, query: &[(&str, &str)]| -> Value {
            let answer = self.ask(&format!("{PANEL}/{path}"), query);
            answer.ok().flatten().unwrap_or_default()
        };
        let summary = ask("summary", &[("issueId", issue)]);
        let kinds = &summary["summary"]["pullrequest"]["byInstanceType"];
        let mut links = Vec::new();
        for kind in kinds.as_object().into_iter().flat_map(|k| k.keys()) {
            let query = [
                ("issueId", issue),
                ("applicationType", kind),
                ("dataType", "pullrequest"),
            ];
            let found = ask("detail", &query);
            for detail in found["detail"].as_array().into_iter().flatten() {
                let requests = detail["pullRequests"].as_array().into_iter().flatten();
                links.extend(requests.filter_map(|r| r["url"].as_str().map(str::to_owned)));
            }
        }
        links
    }

    /// Outer errors are the server's; the inner one says it was not found.
    fn epic(&self, id: &str, members: &[Member]) -> Result<Result<Vec<Child>, String>, String> {
        let issue: Option<Raw> = self.find(&format!("issue/{id}"), &[("fields", "summary")])?;
        if issue.is_none() {
            return Ok(Err(format!("Jira has no {id} that you can see.")));
        }
        let mut owners: HashMap<String, i64> = HashMap::new();
        for member in members {
            if let Ok(user) = self.account(member)? {
                owners.insert(user.name, member.id);
            }
        }
        let fields: Vec<Field> = self.get("field", &[])?;
        let link = fields.iter().find(|f| {
            let custom = f.schema.as_ref().and_then(|s| s.custom.as_deref());
            custom == Some("com.pyxis.greenhopper.jira:gh-epic-link")
        });
        let link = link.and_then(|f| f.id.strip_prefix("customfield_"));
        let jql = match link {
            Some(link) => format!("cf[{link}] = {id} OR parent = {id} ORDER BY key"),
            None => format!("parent = {id} ORDER BY key"),
        };
        let wanted = "summary,status,assignee,duedate,resolutiondate,updated";
        let children = self.search(&jql, wanted)?.into_iter().map(|raw| {
            let field = |name: &str| raw.fields.get(name).unwrap_or(&Value::Null);
            let status = field("status");
            let who = field("assignee");
            let progress = progress(
                status["name"].as_str().unwrap_or_default(),
                status["statusCategory"]["key"].as_str(),
            );
            let day = |name: &str| field(name).as_str().and_then(date);
            Child {
                title: field("summary").as_str().unwrap_or_default().to_owned(),
                member: who["name"].as_str().and_then(|n| owners.get(n)).copied(),
                assignee: who["displayName"].as_str().unwrap_or_default().to_owned(),
                due: field("duedate").as_str().and_then(|d| d.parse().ok()),
                finished: (progress == Status::Done)
                    .then(|| day("resolutiondate").or_else(|| day("updated")))
                    .flatten(),
                progress,
                key: raw.key,
            }
        });
        Ok(Ok(children.collect()))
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

/// Blocking. Reads each ticket by its ID.
pub fn tickets(config: &Config, ids: &[String]) -> HashMap<String, Result<Ticket, String>> {
    let client = Client {
        agent: gitlab::agent(),
        config,
    };
    // A ticket that is not there is an answer too, not a failure.
    gitlab::each(ids, String::clone, |id| client.ticket(id))
        .into_iter()
        .map(|(id, answer)| (id, answer.and_then(|found| found)))
        .collect()
}

/// Blocking. The tickets of an epic, matched to the team by assignee.
pub fn epic(config: &Config, id: &str, members: &[Member]) -> Result<Vec<Child>, String> {
    let client = Client {
        agent: gitlab::agent(),
        config,
    };
    client.epic(id, members)?
}

/// Every company names its statuses, but Jira sorts them into three groups.
fn progress(name: &str, group: Option<&str>) -> Status {
    let name = name.to_lowercase();
    match group {
        Some("done") => Status::Done,
        Some("new") => Status::NotStarted,
        _ if name.contains("review") => Status::InReview,
        _ if name.contains("test") || name.split_whitespace().any(|w| w == "qa") => Status::Testing,
        _ => Status::InProgress,
    }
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
    fn tickets_are_read_by_id_with_their_links() {
        let (url, _) = server(|path| {
            let body = match path {
                p if p.contains("/issue/AB-1?") => {
                    r#"{"id":"501","key":"AB-1","fields":{"summary":"Login","status":
                    {"name":"Code Review","statusCategory":{"key":"indeterminate"}}}}"#
                }
                p if p.ends_with("/issue/AB-1/remotelink") => {
                    r#"[{"object":{"url":"https://git/a/b/-/merge_requests/4"}},
                    {"object":{"url":"https://wiki/page"}}]"#
                }
                "/rest/dev-status/1.0/issue/summary?issueId=501" => {
                    r#"{"summary":{"pullrequest":{"byInstanceType":{"GitLab":{"count":2}}}}}"#
                }
                p if p.contains("/issue/detail?issueId=501&applicationType=GitLab&") => {
                    r#"{"detail":[{"pullRequests":[{"url":"https://git/a/b/-/merge_requests/4"},
                    {"url":"https://git/a/b/-/merge_requests/5"}]}]}"#
                }
                _ => return (404, "{}".into()),
            };
            (200, body.into())
        });
        let found = tickets(&config(url, "secret"), &["AB-0".into(), "AB-1".into()]);
        assert!(found["AB-0"].as_ref().unwrap_err().contains("no AB-0"));
        let ticket = found["AB-1"].as_ref().unwrap();
        assert_eq!(
            (&*ticket.title, &*ticket.status, ticket.progress),
            ("Login", "Code Review", Status::InReview)
        );
        assert_eq!(
            ticket.links,
            [
                "https://git/a/b/-/merge_requests/4",
                "https://git/a/b/-/merge_requests/5"
            ]
        );
        assert_eq!(progress("Closed", Some("done")), Status::Done);
        assert_eq!(progress("Ready for QA", None), Status::Testing);
    }

    #[test]
    fn an_epic_lists_its_tickets_with_the_team_members_who_have_them() {
        let (url, seen) = server(|path| {
            let body = match path {
                p if p.contains("/issue/AB-9?") => r#"{"key":"AB-9","fields":{}}"#.into(),
                "/rest/api/2/field" => r#"[{"id":"customfield_7","name":"Epic Link",
                    "schema":{"custom":"com.pyxis.greenhopper.jira:gh-epic-link"}}]"#
                    .into(),
                p if p.contains("/2/search?") => r#"{"total":2,"issues":[
                    {"key":"AB-10","fields":{"summary":"Form","duedate":"2026-12-29",
                    "assignee":{"name":"maya.l","displayName":"Maya Lee"},
                    "status":{"name":"Closed","statusCategory":{"key":"done"}},
                    "resolutiondate":"2026-12-10T12:00:00.000+0000"}},
                    {"key":"AB-11","fields":{"summary":"Copy","duedate":null,"assignee":null,
                    "status":{"name":"To Do","statusCategory":{"key":"new"}}}}]}"#
                    .into(),
                p => return sample(p),
            };
            (200, body)
        });
        let config = config(url, "secret");
        let found = epic(&config, "AB-9", &[member(1, "Maya", "maya@example.com")]).unwrap();
        assert_eq!((found[0].member, found[1].member), (Some(1), None));
        assert_eq!(found[0].due.unwrap().to_string(), "2026-12-29");
        assert_eq!(found[0].finished.unwrap().to_string(), "2026-12-10");
        assert_eq!(found[1].progress, Status::NotStarted);
        assert!(epic(&config, "AB-8", &[]).unwrap_err().contains("no AB-8"));
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter().any(|r| r.to_lowercase().contains("cf%5b7%5d")),
            "{seen:?}"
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
