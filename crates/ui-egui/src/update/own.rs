//! Updates of a modified build someone else gives out. Such a build names the repository of its own
//! releases and the tag of the release it is, when it is compiled: `SOLIDCRAFT_RELEASES_REPO`
//! (`owner/name`) and `SOLIDCRAFT_RELEASE_TAG` (`my-beta-3`). It then asks that repository, and only
//! a release of the same series (`my-beta-` and a higher number) is an update for it. Its tags are
//! no versions, so SolidCraft's releases, drafts, prereleases and whatever else the repository has
//! are never offered. Without the two variables nothing here is used.
//!
//! The Update window opens the release's page and installs nothing: the one-click update replaces
//! SolidCraft's own two programs (`install`), which would leave the rest of such a folder as it was.

use serde_json::Value;

use super::{FetchError, MAX_RELEASE_BYTES, Release, bound_notes};

const REPO: Option<&str> = named(option_env!("SOLIDCRAFT_RELEASES_REPO"));
const TAG: Option<&str> = named(option_env!("SOLIDCRAFT_RELEASE_TAG"));
// A build that names them wrongly would look for updates in the wrong place, or never find one.
const _: () = assert!(REPO.is_some() == TAG.is_some(), "SOLIDCRAFT_RELEASES_REPO and SOLIDCRAFT_RELEASE_TAG go together");
const _: () = assert!(
    match TAG {
        Some(tag) => split(tag).is_some(),
        None => true,
    },
    "SOLIDCRAFT_RELEASE_TAG has to end in a dash and a number, as my-beta-3"
);

/// How many releases one check looks through, newest first. The host's answer is at most 1 MB.
const LISTED: usize = 30;

/// An empty variable names nothing.
const fn named(variable: Option<&str>) -> Option<&str> {
    match variable {
        Some(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// Where the number of a tag `<series>-<number>` starts, and the number: one to six digits, the first
/// one not 0.
const fn split(tag: &str) -> Option<(usize, u32)> {
    let bytes = tag.as_bytes();
    let (mut at, mut number, mut unit) = (bytes.len(), 0, 1);
    while at > 0 && bytes[at - 1].is_ascii_digit() {
        if bytes.len() - at == 6 {
            return None;
        }
        at -= 1;
        number += (bytes[at] - b'0') as u32 * unit;
        unit *= 10;
    }
    if at == bytes.len() || at < 2 || bytes[at - 1] != b'-' || bytes[at] == b'0' { None } else { Some((at, number)) }
}

/// The releases a build is one of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Series {
    repo: &'static str,
    /// This build's own release.
    tag: &'static str,
}

impl Series {
    /// This build's, when it names one.
    pub const THIS: Option<Self> = match (REPO, TAG) {
        (Some(repo), Some(tag)) => Some(Self { repo, tag }),
        _ => None,
    };

    #[cfg(test)]
    pub(crate) const fn of(repo: &'static str, tag: &'static str) -> Self {
        Self { repo, tag }
    }

    /// The one request a check makes.
    pub fn api(&self) -> String {
        format!("https://api.github.com/repos/{}/releases?per_page={LISTED}", self.repo)
    }

    /// The number of a release of this series.
    fn number(&self, tag: &str) -> Option<u32> {
        let (own, _) = split(self.tag)?;
        split(tag).filter(|(at, _)| tag.get(..*at) == self.tag.get(..own)).map(|(_, number)| number)
    }

    /// `tag` is a later release of this series than the build itself.
    pub fn is_newer(&self, tag: &str) -> bool {
        self.number(tag) > self.number(self.tag)
    }

    /// The release the build is.
    pub fn tag(&self) -> &'static str {
        self.tag
    }

    /// The build, in words.
    pub fn this(&self) -> String {
        words(self.tag)
    }

    /// The newest release of this series in GitHub's list of the repository's releases. Its page is
    /// the one GitHub has for the tag, whatever the answer says.
    pub fn newest(&self, json: &[u8]) -> Result<Release, FetchError> {
        if json.len() > MAX_RELEASE_BYTES {
            return Err(FetchError::Failed("release response is too large".into()));
        }
        let list: Vec<Value> = serde_json::from_slice(json).map_err(|e| FetchError::Failed(format!("unexpected answer from GitHub: {e}")))?;
        let text = |release: &Value, key: &str| release.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        // Only what says that it is neither: an answer without the two is not GitHub's.
        let public = |release: &&Value| ["draft", "prerelease"].iter().all(|key| release.get(key).and_then(Value::as_bool) == Some(false));
        let of_series = list.iter().filter(public).filter_map(|release| Some((self.number(&text(release, "tag_name"))?, release)));
        let Some((_, newest)) = of_series.max_by_key(|(number, _)| *number) else {
            return Err(FetchError::Failed(format!("github.com/{} lists no release of this series", self.repo)));
        };
        let tag = text(newest, "tag_name");
        Ok(Release {
            name: words(&tag),
            page: format!("https://github.com/{}/releases/tag/{tag}", self.repo),
            notes: bound_notes(text(newest, "body")),
            tag,
            assets: Vec::new(),
            from_feed: false,
            translated_notes: None,
            notes_retry_after_s: None,
        })
    }
}

/// A tag as the window says it: `all-in-one-beta-3` is `all-in-one beta 3`.
pub fn words(tag: &str) -> String {
    let Some((series, number)) = tag.rsplit_once('-') else { return tag.to_owned() };
    match series.rsplit_once('-') {
        Some((name, kind)) => format!("{name} {kind} {number}"),
        None => format!("{series} {number}"),
    }
}

#[cfg(test)]
#[cfg(not(feature = "mas"))]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::super::{HttpGet, Status, available, check_now, install_method, offered};
    use super::*;
    use crate::scenario::{Harness, rect_of};

    const THIRD: Series = Series::of("someone/solidcraft", "all-in-one-beta-3");

    fn release(tag: &str) -> Value {
        json!({"tag_name": tag, "name": "SolidCraft 9.9.9", "draft": false, "prerelease": false, "body": format!("Notes of {tag}"),
               "html_url": "https://example.com/elsewhere", "assets": [{"name": "solidcraft-windows-x64-portable.zip", "browser_download_url": "https://example.com/x.zip", "size": 1}]})
    }

    fn list(releases: &[Value]) -> Vec<u8> {
        serde_json::to_vec(releases).unwrap()
    }

    #[test]
    fn a_tag_of_a_series_ends_in_its_number() {
        assert_eq!(split("all-in-one-beta-3"), Some((16, 3)));
        assert_eq!(split("all-in-one-beta-120").map(|(_, number)| number), Some(120));
        for no in ["", "3", "-3", "beta", "beta-", "beta3", "beta-03", "beta-0", "beta-1234567", "v0.48.0-all-b6897a6b"] {
            assert_eq!(split(no), None, "{no}");
        }
        assert_eq!(words("all-in-one-beta-3"), "all-in-one beta 3");
        assert_eq!(words("beta-3"), "beta 3");
    }

    /// Numbers are compared as numbers, and only within the series.
    #[test]
    fn only_a_higher_number_of_the_same_series_is_newer() {
        for newer in ["all-in-one-beta-4", "all-in-one-beta-10"] {
            assert!(THIRD.is_newer(newer), "{newer}");
        }
        let others = ["v0.48.0-all-b6897a6b", "v9.9.9", "v0.79.0", "9.9.9", "all-in-one-beta-4-test", "all-in-one-beta-v4", "beta-4", "other-beta-4"];
        for no in others.into_iter().chain(["all-in-one-beta-3", "all-in-one-beta-2", "all-in-one-beta-04", "All-in-one-beta-4", ""]) {
            assert!(!THIRD.is_newer(no), "{no}");
        }
    }

    #[test]
    fn the_newest_of_the_series_is_taken_from_a_mixed_list() {
        let mut draft = release("all-in-one-beta-12");
        draft["draft"] = json!(true);
        let mut early = release("all-in-one-beta-11");
        early["prerelease"] = json!(true);
        let mut unsaid = release("all-in-one-beta-13");
        unsaid.as_object_mut().unwrap().remove("draft");
        let all = [
            release("v0.48.0-all-b6897a6b"),
            release("v9.9.9"),
            draft,
            early,
            unsaid,
            release("all-in-one-beta-9"),
            release("all-in-one-beta-10"),
            release("all-in-one-beta-2"),
        ];
        let newest = THIRD.newest(&list(&all)).unwrap();
        assert_eq!((newest.tag.as_str(), newest.name.as_str()), ("all-in-one-beta-10", "all-in-one beta 10"));
        assert_eq!(newest.page, "https://github.com/someone/solidcraft/releases/tag/all-in-one-beta-10");
        assert_eq!(newest.notes, "Notes of all-in-one-beta-10");
        assert!(newest.assets.is_empty(), "nothing of it is downloaded here");
        for nothing in [list(&[]), list(&all[..5]), b"{}".to_vec(), b"no".to_vec()] {
            assert!(THIRD.newest(&nothing).is_err());
        }
    }

    /// The window of a build of a series, with the host answering `answer` to every request, and what
    /// was asked.
    fn window(answer: Vec<u8>) -> (Harness, Arc<Mutex<Vec<String>>>) {
        let mut h = Harness::new();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let get: HttpGet = Arc::new(move |url| {
            log.lock().unwrap().push(url.to_owned());
            Ok(answer.clone())
        });
        h.app.services.http_get = Some(get);
        let download: super::super::install::HttpDownload = Arc::new(|_, _, _| Err(FetchError::Failed("nothing is downloaded".into())));
        h.app.services.http_download = Some(download);
        h.app.updater.series = Some(THIRD);
        (h, asked)
    }

    fn checked(h: &mut Harness) {
        for _ in 0..500 {
            h.frame();
            if h.app.updater.rx.is_none() && h.app.updater.status != Status::Checking {
                h.frames(2);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("the check did not end");
    }

    /// A new beta shows by itself, under its own name, and the window leads to its page.
    #[test]
    fn a_build_of_a_series_offers_its_next_release_and_opens_its_page() {
        let (mut h, asked) = window(list(&[release("v9.9.9"), release("all-in-one-beta-4"), release("all-in-one-beta-3")]));
        assert!(available(&mut h.app), "it checks, though it is no build of the release workflow");
        checked(&mut h);
        assert_eq!(*asked.lock().unwrap(), ["https://api.github.com/repos/someone/solidcraft/releases?per_page=30"]);
        assert_eq!(offered(&h.app).map(|r| r.tag.as_str()), Some("all-in-one-beta-4"));
        assert!(h.widget("Update to all-in-one beta 4").is_some());
        let pill = rect_of("titlebar:update").unwrap();
        h.call("ui.click", json!({"x": pill.center().x, "y": pill.center().y}));
        h.frames(3);
        assert!(h.app.updater.open);
        assert_eq!(install_method(&mut h.app), None);
        for shown in ["all-in-one beta 4 is available", "You have all-in-one beta 3.", "Open release page", "Skip this version"] {
            assert!(h.widget(shown).is_some(), "{shown}");
        }
        for not in ["Update now", "Download in web browser"] {
            assert!(h.widget(not).is_none(), "{not}");
        }
        // Skipped: it is not offered again, and the one after it is.
        let skip = h.widget("Skip this version").unwrap();
        h.call("ui.click", json!({"x": skip[0], "y": skip[1]}));
        h.frames(2);
        assert!(!h.app.updater.open && offered(&h.app).is_none());
        h.app.updater.release = Some(THIRD.newest(&list(&[release("all-in-one-beta-5")])).unwrap());
        assert!(offered(&h.app).is_some());
    }

    #[test]
    fn a_build_of_a_series_is_up_to_date_whatever_else_is_released() {
        let (mut h, _) = window(list(&[release("v9.9.9"), release("v0.48.0-all-b6897a6b"), release("all-in-one-beta-3")]));
        checked(&mut h);
        assert!(offered(&h.app).is_none() && rect_of("titlebar:update").is_none());
        let ctx = h.ctx.clone();
        check_now(&mut h.app, &ctx);
        checked(&mut h);
        assert_eq!(h.app.updater.status, Status::UpToDate);
        for shown in ["all-in-one beta 3 is the newest beta.", "You have all-in-one beta 3."] {
            assert!(h.widget(shown).is_some(), "{shown}");
        }
    }

    /// An organization that says where updates come from, or up to which version, means SolidCraft's.
    #[test]
    fn a_build_of_a_series_asks_nobody_where_an_organization_sets_the_updates() {
        for policy in
            [r#"{"UpdateFeedUrl": "https://updates.example.com/latest.json"}"#, r#"{"UpdateMaxVersion": "9.0.0"}"#, r#"{"CheckForUpdates": 0}"#]
        {
            let (mut h, asked) = window(list(&[release("all-in-one-beta-4")]));
            h.app.policy = crate::policy::Policy::from_json(policy);
            h.frames(3);
            assert!(!available(&mut h.app), "{policy}");
            assert!(asked.lock().unwrap().is_empty() && h.app.updater.rx.is_none(), "{policy}");
        }
    }
}
