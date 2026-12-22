//! The page a changed file shows on, read from the `feature.ts` that declares it: its route, its
//! tab or its section of Settings.
use super::{Page, Tab};
use crate::{Result, Runner, api, require, shot, workspace};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

/// A route a `feature.ts` declares: its id, whether it's the platform owner's, and whether it
/// draws a DSP's Settings.
#[derive(Debug, PartialEq, Eq)]
struct Route {
    id: String,
    platform: bool,
    settings: bool,
}

/// The routes a `feature.ts` declares in its `routes: [...]`: the id and scope at each entry's
/// own level, not those of what it holds.
fn routes(text: &str) -> Vec<Route> {
    entries(text, "routes")
        .iter()
        .filter_map(|entry| {
            Some(Route {
                id: field(entry, "id")?,
                platform: field(entry, "scope").as_deref() == Some("platform"),
                settings: entry.contains("hostsSettings: true"),
            })
        })
        .collect()
}
/// A Settings section an owner draws, by its id, with the modules its `load` imports.
struct Section {
    id: String,
    modules: Vec<PathBuf>,
}
/// The Settings sections the `feature.ts` at `file` draws in its `settingsSections: [...]`, each
/// written there or a name it imports from another file.
fn sections(file: &Path, text: &str) -> Vec<Section> {
    items(text, "settingsSections")
        .iter()
        .filter_map(|item| match item.starts_with('{') {
            true => section(file, text, item),
            false => {
                let (from, text) = imported(file, text, item)?;
                section(&from, &text, object(&text, item)?)
            }
        })
        .collect()
}
/// A section as `item`, in the file at `file` that holds `text`, declares it: its id, and what
/// its `load` imports, there or in the function it names.
fn section(file: &Path, text: &str, item: &str) -> Option<Section> {
    let id = field(item, "id")?;
    let mut modules = references(file, item);
    if modules.is_empty() {
        let name = match item.split("load: ").nth(1) {
            Some(rest) => rest
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()?
                .to_owned(),
            None => "load".to_owned(),
        };
        let start = text.find(&format!("const {name} = "))?;
        let statement = text[start..].split(";\n").next()?;
        modules = references(file, statement);
    }
    Some(Section { id, modules })
}
/// The file `name` is imported from in the file at `file`, which holds `text`, and what it holds.
fn imported(file: &Path, text: &str, name: &str) -> Option<(PathBuf, String)> {
    text.split("import {").skip(1).find_map(|import| {
        let (names, rest) = import.split_once("} from '")?;
        if !names.split(',').any(|each| each.trim() == name) {
            return None;
        }
        let from = resolve(file.parent()?, rest.split('\'').next()?)?;
        let text = fs::read_to_string(&from).ok()?;
        Some((from, text))
    })
}
/// The object `const <name>` is declared as in `text`, from its `{` to its `}`.
fn object<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("const {name}"))?;
    let open = start + text[start..].find('{')?;
    let mut depth = 0;
    for (at, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[open..=open + at]);
                }
            }
            _ => {}
        }
    }
    None
}
/// Each item of the list `<key>: [...]` in `text`, whole, as written between its commas.
fn items(text: &str, key: &str) -> Vec<String> {
    let opening = format!("{key}: [");
    let Some(start) = text.find(&opening) else {
        return vec![];
    };
    let mut items = vec![];
    let (mut depth, mut quote, mut item) = (0usize, None, String::new());
    for c in text[start + opening.len()..].chars() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"' | '`') => quote = Some(c),
            (None, '[' | '{' | '(') => depth += 1,
            (None, ']' | '}' | ')') if depth == 0 => break,
            (None, ']' | '}' | ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                items.push(std::mem::take(&mut item));
                continue;
            }
            _ => {}
        }
        item.push(c);
    }
    items.push(item);
    items
        .into_iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}
/// The files a module's text imports by a relative path, `import ... from`, a stylesheet's
/// `import` and `import(...)`, as the file at `file` reaches them.
fn references(file: &Path, text: &str) -> Vec<PathBuf> {
    imports(file, text, &["from '", "import '", "import('"])
}
/// The files a module's text loads when they're needed, `import(...)`: a page's, as its owner's
/// `feature.ts` loads it.
fn loaded(file: &Path, text: &str) -> Vec<PathBuf> {
    imports(file, text, &["import('"])
}
/// The files a module's text imports by a relative path after one of `keywords`.
fn imports(file: &Path, text: &str, keywords: &[&str]) -> Vec<PathBuf> {
    let Some(folder) = file.parent() else {
        return vec![];
    };
    keywords
        .iter()
        .flat_map(|keyword| {
            text.match_indices(keyword)
                .map(move |(at, _)| at + keyword.len())
        })
        .filter_map(|at| text[at..].split('\'').next())
        .filter(|spec| spec.starts_with('.'))
        .filter_map(|spec| resolve(folder, spec))
        .collect()
}
/// The file a relative import names from `folder`: as written, or for a `.js`, the TypeScript
/// it's built from.
fn resolve(folder: &Path, spec: &str) -> Option<PathBuf> {
    let path = workspace::normal(&folder.join(spec));
    let bare = path.with_extension("");
    [
        path.clone(),
        bare.with_extension("ts"),
        bare.with_extension("tsx"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}
/// Every file in `owner`'s folder that `modules` reach by their imports, themselves too.
fn reach(owner: &Path, modules: &[PathBuf]) -> HashSet<PathBuf> {
    let mut reached = HashSet::new();
    let mut next = modules.to_vec();
    while let Some(file) = next.pop() {
        if !file.starts_with(owner) || !reached.insert(file.clone()) {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&file) {
            next.extend(references(&file, &text));
        }
    }
    reached
}
/// The text of each entry of the list a `feature.ts` declares as `<key>: [...]`, each entry's
/// own: what's nested in it is left out.
fn entries(text: &str, key: &str) -> Vec<String> {
    let opening = format!("{key}: [");
    let Some(start) = text.find(&opening) else {
        return vec![];
    };
    let mut entries = vec![];
    let (mut depth, mut entry) = (0usize, String::new());
    for c in text[start + opening.len() - 1..].chars() {
        match c {
            '[' | '{' | '(' => depth += 1,
            ']' | '}' | ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                if depth == 1 && c == '}' {
                    entries.push(std::mem::take(&mut entry));
                }
                continue;
            }
            _ => {}
        }
        if depth == 2 && !matches!(c, '{') {
            entry.push(c);
        }
    }
    entries
}
/// The quoted value of `name` in an entry's own text.
fn field(entry: &str, name: &str) -> Option<String> {
    let rest = entry.split(&format!("{name}: '")).nth(1)?;
    Some(rest.split('\'').next()?.to_owned())
}
/// A component's name as a tab's id: `MealBreaks` is `meal-breaks`.
fn kebab(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !id.is_empty() {
            id.push('-');
        }
        id.push(c.to_ascii_lowercase());
    }
    id
}

/// The page a UI file belongs to. A file a Settings section of its owner's reaches by its imports,
/// and nothing else its owner's `feature.ts` loads when needed does, as its pages, shows that
/// section; so does any of an
/// owner with sections and no routes, its first section. Otherwise, of the owner's routes, the one
/// its folder under `frontend/` is named for, else the first, on the tab a folder under `tabs/` or
/// a `<Name>Tab` file is named for; the DSP's landing page when its owner has none.
pub(super) fn page(root: &Path, path: &str) -> Page {
    let landing = Page::default();
    let Some((owner, inside)) = path.split_once("/frontend/") else {
        return landing;
    };
    let manifest = root.join(owner).join("frontend/feature.ts");
    let Ok(text) = fs::read_to_string(&manifest) else {
        return landing;
    };
    let routes = routes(&text);
    let sections = sections(&manifest, &text);
    let (owner, file) = (
        workspace::normal(&root.join(owner)),
        workspace::normal(&root.join(path)),
    );
    let drawn: Vec<&PathBuf> = sections.iter().flat_map(|s| &s.modules).collect();
    let others: Vec<PathBuf> = loaded(&manifest, &text)
        .into_iter()
        .filter(|module| !drawn.contains(&module))
        .collect();
    let section = match reach(&owner, &others).contains(&file) {
        true => None,
        false => sections
            .iter()
            .find(|section| reach(&owner, &section.modules).contains(&file)),
    }
    .or(sections.first().filter(|_| routes.is_empty()));
    if let Some(section) = section {
        return Page {
            tab: Some(Tab::Section(section.id.clone())),
            ..landing
        };
    }
    let folder = inside.split('/').next().unwrap_or_default();
    let stem = Path::new(inside)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let Some(route) = routes.iter().find(|r| r.id == folder).or(routes.first()) else {
        return landing;
    };
    let tab = match inside.strip_prefix("tabs/") {
        Some(rest) => Path::new(rest)
            .components()
            .next()
            .and_then(|first| Path::new(first.as_os_str()).file_stem()?.to_str())
            .map(str::to_owned),
        None => stem.strip_suffix("Tab").map(kebab),
    };
    Page {
        id: Some(route.id.clone()),
        platform: route.platform,
        query: None,
        tab: tab.map(Tab::Id),
    }
}

/// The route that draws a DSP's Settings, of every owner's.
pub(super) fn settings_route(root: &Path) -> Option<String> {
    let owners = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|kind| !kind.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|kind| fs::read_dir(kind.path()).ok())
        .flatten()
        .flatten();
    owners
        .filter_map(|owner| fs::read_to_string(owner.path().join("frontend/feature.ts")).ok())
        .flat_map(|text| routes(&text))
        .find(|route| route.settings)
        .map(|route| route.id)
}
/// The page of Settings the server puts `section` on, as the owner sees the DSP `dsp` names, else
/// the first.
pub(super) fn settings_page(
    root: &Path,
    section: &str,
    dsp: Option<&str>,
    runner: &dyn Runner,
) -> Result<Option<String>> {
    let server = api::Server::find(root)?;
    let (_, session) = api::sign_in(&server, api::OWNER, None, runner)?;
    let open = shot::Open {
        page: None,
        dsp,
        platform: false,
        tab: None,
        widget: None,
    };
    let dsps = session["dsps"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let dsp = open.dsp_id(dsps)?;
    let dsp = dsp.as_str();
    let answer = api::request(
        &server,
        api::Call {
            method: "GET",
            path: "/api/dsp/settings",
            dsp: Some(dsp),
            who: None,
            data: None,
        },
        runner,
    )?;
    require(
        answer.status == 200,
        &format!("Settings answered {}: {}", answer.status, answer.body),
    )?;
    let settings: serde_json::Value = serde_json::from_str(&answer.body)?;
    Ok(placed(&settings, section))
}
/// The page a Settings answer puts `section` on.
pub(super) fn placed(settings: &serde_json::Value, section: &str) -> Option<String> {
    settings["sections"]
        .as_array()?
        .iter()
        .find(|each| each["id"] == section)?["page"]
        .as_str()
        .map(str::to_owned)
}
