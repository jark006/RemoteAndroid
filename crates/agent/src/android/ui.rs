use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};
use roxmltree::Document;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{require_success, run};
use super::{TMP_DIR, now_ms};

const UI_DUMP_TIMEOUT: Duration = Duration::from_secs(25);
const CACHE_TTL: Duration = Duration::from_millis(2500);
const TEXT_OUTPUT_LIMIT: usize = 400;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    pub text: Option<String>,
    pub text_contains: Option<String>,
    pub text_regex: Option<String>,
    pub desc: Option<String>,
    pub desc_contains: Option<String>,
    pub desc_regex: Option<String>,
    pub rid: Option<String>,
    pub rid_contains: Option<String>,
    pub rid_regex: Option<String>,
    pub class: Option<String>,
    pub class_contains: Option<String>,
    pub class_regex: Option<String>,
    pub package: Option<String>,
    pub package_contains: Option<String>,
    pub clickable: Option<bool>,
    pub long_clickable: Option<bool>,
    pub scrollable: Option<bool>,
    pub checkable: Option<bool>,
    pub checked: Option<bool>,
    pub enabled: Option<bool>,
    pub focusable: Option<bool>,
    pub focused: Option<bool>,
    pub selected: Option<bool>,
    pub editable: Option<bool>,
    pub password: Option<bool>,
    pub visible: Option<bool>,
    pub case_sensitive: Option<bool>,
}

impl Selector {
    pub fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.text_contains.is_none()
            && self.text_regex.is_none()
            && self.desc.is_none()
            && self.desc_contains.is_none()
            && self.desc_regex.is_none()
            && self.rid.is_none()
            && self.rid_contains.is_none()
            && self.rid_regex.is_none()
            && self.class.is_none()
            && self.class_contains.is_none()
            && self.class_regex.is_none()
            && self.package.is_none()
            && self.package_contains.is_none()
            && self.clickable.is_none()
            && self.long_clickable.is_none()
            && self.scrollable.is_none()
            && self.checkable.is_none()
            && self.checked.is_none()
            && self.enabled.is_none()
            && self.focusable.is_none()
            && self.focused.is_none()
            && self.selected.is_none()
            && self.editable.is_none()
            && self.password.is_none()
            && self.visible.is_none()
    }
}

struct CompiledSelector {
    text: Option<String>,
    text_contains: Option<String>,
    text_regex: Option<Regex>,
    desc: Option<String>,
    desc_contains: Option<String>,
    desc_regex: Option<Regex>,
    rid: Option<String>,
    rid_contains: Option<String>,
    rid_regex: Option<Regex>,
    class: Option<String>,
    class_contains: Option<String>,
    class_regex: Option<Regex>,
    package: Option<String>,
    package_contains: Option<String>,
    clickable: Option<bool>,
    long_clickable: Option<bool>,
    scrollable: Option<bool>,
    checkable: Option<bool>,
    checked: Option<bool>,
    enabled: Option<bool>,
    focusable: Option<bool>,
    focused: Option<bool>,
    selected: Option<bool>,
    editable: Option<bool>,
    password: Option<bool>,
    visible: Option<bool>,
    case_sensitive: bool,
}

impl Selector {
    fn compile(&self) -> AgentResult<CompiledSelector> {
        let case_sensitive = self.case_sensitive.unwrap_or(false);
        let compile = |pattern: &Option<String>, name: &str| -> AgentResult<Option<Regex>> {
            pattern
                .as_ref()
                .map(|pattern| {
                    RegexBuilder::new(pattern)
                        .case_insensitive(!case_sensitive)
                        .build()
                        .map_err(|error| {
                            AgentError::invalid(format!("invalid {name} regex: {error}"))
                        })
                })
                .transpose()
        };
        Ok(CompiledSelector {
            text: self.text.clone(),
            text_contains: self.text_contains.clone(),
            text_regex: compile(&self.text_regex, "text_regex")?,
            desc: self.desc.clone(),
            desc_contains: self.desc_contains.clone(),
            desc_regex: compile(&self.desc_regex, "desc_regex")?,
            rid: self.rid.clone(),
            rid_contains: self.rid_contains.clone(),
            rid_regex: compile(&self.rid_regex, "rid_regex")?,
            class: self.class.clone(),
            class_contains: self.class_contains.clone(),
            class_regex: compile(&self.class_regex, "class_regex")?,
            package: self.package.clone(),
            package_contains: self.package_contains.clone(),
            clickable: self.clickable,
            long_clickable: self.long_clickable,
            scrollable: self.scrollable,
            checkable: self.checkable,
            checked: self.checked,
            enabled: self.enabled,
            focusable: self.focusable,
            focused: self.focused,
            selected: self.selected,
            editable: self.editable,
            password: self.password,
            visible: self.visible,
            case_sensitive,
        })
    }
}

impl CompiledSelector {
    fn matches(&self, node: &UiNode) -> bool {
        let ci = !self.case_sensitive;
        if !text_match(
            &node.text,
            self.text.as_deref(),
            self.text_contains.as_deref(),
            self.text_regex.as_ref(),
            ci,
        ) {
            return false;
        }
        if !text_match(
            &node.desc,
            self.desc.as_deref(),
            self.desc_contains.as_deref(),
            self.desc_regex.as_ref(),
            ci,
        ) {
            return false;
        }
        if !rid_match(
            &node.rid,
            self.rid.as_deref(),
            self.rid_contains.as_deref(),
            self.rid_regex.as_ref(),
            ci,
        ) {
            return false;
        }
        if !class_match(
            &node.class,
            self.class.as_deref(),
            self.class_contains.as_deref(),
            self.class_regex.as_ref(),
            ci,
        ) {
            return false;
        }
        if let Some(package) = self.package.as_deref()
            && !eq(&node.package, package, ci)
        {
            return false;
        }
        if let Some(package) = self.package_contains.as_deref()
            && !contains(&node.package, package, ci)
        {
            return false;
        }
        if let Some(value) = self.clickable
            && node.clickable != value
        {
            return false;
        }
        if let Some(value) = self.long_clickable
            && node.long_clickable != value
        {
            return false;
        }
        if let Some(value) = self.scrollable
            && node.scrollable != value
        {
            return false;
        }
        if let Some(value) = self.checkable
            && node.checkable != value
        {
            return false;
        }
        if let Some(value) = self.checked
            && node.checked != value
        {
            return false;
        }
        if let Some(value) = self.enabled
            && node.enabled != value
        {
            return false;
        }
        if let Some(value) = self.focusable
            && node.focusable != value
        {
            return false;
        }
        if let Some(value) = self.focused
            && node.focused != value
        {
            return false;
        }
        if let Some(value) = self.selected
            && node.selected != value
        {
            return false;
        }
        if let Some(value) = self.editable
            && node.editable != value
        {
            return false;
        }
        if let Some(value) = self.password
            && node.password != value
        {
            return false;
        }
        if let Some(value) = self.visible
            && node.visible() != value
        {
            return false;
        }
        true
    }
}

fn eq(value: &str, expected: &str, ci: bool) -> bool {
    if ci {
        value.to_lowercase() == expected.to_lowercase()
    } else {
        value == expected
    }
}

fn contains(value: &str, expected: &str, ci: bool) -> bool {
    if ci {
        value.to_lowercase().contains(&expected.to_lowercase())
    } else {
        value.contains(expected)
    }
}

fn text_match(
    value: &str,
    exact: Option<&str>,
    contains_value: Option<&str>,
    regex: Option<&Regex>,
    ci: bool,
) -> bool {
    if let Some(expected) = exact
        && !eq(value, expected, ci)
    {
        return false;
    }
    if let Some(expected) = contains_value
        && !contains(value, expected, ci)
    {
        return false;
    }
    if let Some(regex) = regex
        && !regex.is_match(value)
    {
        return false;
    }
    true
}

fn rid_match(
    value: &str,
    exact: Option<&str>,
    contains_value: Option<&str>,
    regex: Option<&Regex>,
    ci: bool,
) -> bool {
    if let Some(expected) = exact {
        let id_part = value.rsplit(":id/").next().unwrap_or(value);
        let expected_part = expected.rsplit(":id/").next().unwrap_or(expected);
        let matched = if expected.contains(':') || expected.contains('/') {
            eq(value, expected, ci)
        } else {
            eq(id_part, expected_part, ci)
        };
        if !matched {
            return false;
        }
    }
    if let Some(expected) = contains_value
        && !contains(value, expected, ci)
    {
        return false;
    }
    if let Some(regex) = regex
        && !regex.is_match(value)
    {
        return false;
    }
    true
}

fn class_match(
    value: &str,
    exact: Option<&str>,
    contains_value: Option<&str>,
    regex: Option<&Regex>,
    ci: bool,
) -> bool {
    if let Some(expected) = exact {
        let short = short_class(value);
        if !(eq(value, expected, ci) || eq(short, expected, ci)) {
            return false;
        }
    }
    if let Some(expected) = contains_value
        && !contains(value, expected, ci)
    {
        return false;
    }
    if let Some(regex) = regex
        && !regex.is_match(value)
    {
        return false;
    }
    true
}

fn short_class(class: &str) -> &str {
    class.rsplit('.').next().unwrap_or(class)
}

#[derive(Debug, Clone)]
pub struct UiNode {
    pub id: usize,
    pub parent: Option<usize>,
    pub depth: usize,
    pub index: usize,
    pub text: String,
    pub desc: String,
    pub rid: String,
    pub class: String,
    pub package: String,
    pub bounds: [i32; 4],
    pub clickable: bool,
    pub long_clickable: bool,
    pub scrollable: bool,
    pub checkable: bool,
    pub checked: bool,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub selected: bool,
    pub password: bool,
    pub editable: bool,
    pub child_count: usize,
}

impl UiNode {
    pub fn visible(&self) -> bool {
        self.bounds[2] > self.bounds[0] && self.bounds[3] > self.bounds[1]
    }

    pub fn width(&self) -> i32 {
        (self.bounds[2] - self.bounds[0]).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bounds[3] - self.bounds[1]).max(0)
    }

    pub fn center(&self) -> (i32, i32) {
        (
            self.bounds[0] + self.width() / 2,
            self.bounds[1] + self.height() / 2,
        )
    }

    pub fn interesting(&self) -> bool {
        self.visible()
            && (!self.text.is_empty()
                || !self.desc.is_empty()
                || !self.rid.is_empty()
                || self.clickable
                || self.long_clickable
                || self.scrollable
                || self.checkable
                || self.focused
                || self.editable)
    }

    fn json(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".to_string(), json!(self.id));
        map.insert("depth".to_string(), json!(self.depth));
        if let Some(parent) = self.parent {
            map.insert("parent".to_string(), json!(parent));
        }
        if !self.text.is_empty() {
            map.insert("text".to_string(), json!(truncate(&self.text)));
        }
        if !self.desc.is_empty() {
            map.insert("desc".to_string(), json!(truncate(&self.desc)));
        }
        if !self.rid.is_empty() {
            map.insert("rid".to_string(), json!(self.rid));
        }
        if !self.class.is_empty() {
            map.insert("class".to_string(), json!(self.class));
        }
        if !self.package.is_empty() {
            map.insert("pkg".to_string(), json!(self.package));
        }
        map.insert("bounds".to_string(), json!(self.bounds));
        let (x, y) = self.center();
        map.insert("center".to_string(), json!([x, y]));
        if self.child_count > 0 {
            map.insert("children".to_string(), json!(self.child_count));
        }
        for (name, value) in [
            ("clickable", self.clickable),
            ("long_clickable", self.long_clickable),
            ("scrollable", self.scrollable),
            ("checkable", self.checkable),
            ("checked", self.checked),
            ("focusable", self.focusable),
            ("focused", self.focused),
            ("selected", self.selected),
            ("password", self.password),
            ("editable", self.editable),
        ] {
            if value {
                map.insert(name.to_string(), json!(true));
            }
        }
        if !self.enabled {
            map.insert("enabled".to_string(), json!(false));
        }
        Value::Object(map)
    }
}

fn truncate(value: &str) -> String {
    if value.chars().count() <= TEXT_OUTPUT_LIMIT {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(TEXT_OUTPUT_LIMIT).collect();
    truncated.push('…');
    truncated
}

#[derive(Debug, Clone)]
pub struct UiTree {
    pub nodes: Vec<UiNode>,
    pub rotation: u32,
    pub width: u32,
    pub height: u32,
    pub package: String,
    pub captured_at: Instant,
    pub dump_ms: u64,
    pub xml_bytes: usize,
    pub source: &'static str,
}

struct Cache {
    tree: UiTree,
    stored_at: Instant,
}

static CACHE: OnceLock<Mutex<Option<Cache>>> = OnceLock::new();

fn cache() -> &'static Mutex<Option<Cache>> {
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_cache() {
    *cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn cached_tree(max_age: Duration) -> Option<UiTree> {
    let guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .as_ref()
        .and_then(|cache| (cache.stored_at.elapsed() <= max_age).then(|| cache.tree.clone()))
}

fn store_tree(tree: &UiTree) {
    *cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Cache {
        tree: tree.clone(),
        stored_at: Instant::now(),
    });
}

pub fn tree(fresh: bool) -> AgentResult<UiTree> {
    if !fresh && let Some(tree) = cached_tree(CACHE_TTL) {
        return Ok(tree);
    }
    let tree = dump_tree()?;
    store_tree(&tree);
    Ok(tree)
}

fn dump_tree() -> AgentResult<UiTree> {
    let started = Instant::now();
    if let Ok(xml) = super::ui_helper::dump_xml() {
        let xml_bytes = xml.len();
        if let Ok(parsed) = parse_xml(&xml) {
            return Ok(UiTree {
                nodes: parsed.nodes,
                rotation: parsed.rotation,
                width: parsed.width,
                height: parsed.height,
                package: parsed.package,
                captured_at: Instant::now(),
                dump_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                xml_bytes,
                source: "uiautomation",
            });
        }
    }
    let temp = tempfile::Builder::new()
        .prefix("remote-android-ui-")
        .suffix(".xml")
        .tempfile_in(TMP_DIR)
        .map_err(|error| AgentError::io("create UI dump temporary file", error))?;
    let path = temp.path().to_string_lossy().to_string();
    let mut last_output = None;
    let mut xml = None;
    for attempt in 0..3u32 {
        let args = if attempt == 1 {
            vec!["dump", path.as_str()]
        } else {
            vec!["dump", "--compressed", path.as_str()]
        };
        let output = run("/system/bin/uiautomator", &args, UI_DUMP_TIMEOUT)?;
        last_output = Some(output.clone());
        match std::fs::read_to_string(temp.path()) {
            Ok(text) if !text.trim().is_empty() => {
                xml = Some(text);
                break;
            }
            _ => {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        if output.timed_out {
            break;
        }
    }
    let xml = match xml {
        Some(xml) => xml,
        None => {
            let detail = last_output
                .map(|output| output.diagnostic())
                .unwrap_or_default();
            return Err(AgentError::command(format!(
                "uiautomator dump failed: {detail}"
            )));
        }
    };
    let xml_bytes = xml.len();
    let parsed = parse_xml(&xml)?;
    Ok(UiTree {
        nodes: parsed.nodes,
        rotation: parsed.rotation,
        width: parsed.width,
        height: parsed.height,
        package: parsed.package,
        captured_at: Instant::now(),
        dump_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
        xml_bytes,
        source: "uiautomator",
    })
}

struct Parsed {
    nodes: Vec<UiNode>,
    rotation: u32,
    width: u32,
    height: u32,
    package: String,
}

fn parse_xml(xml: &str) -> AgentResult<Parsed> {
    let document = Document::parse(xml)
        .map_err(|error| AgentError::command(format!("parse UI XML: {error}")))?;
    let root = document.root_element();
    let rotation = root
        .attribute("rotation")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let mut nodes = Vec::new();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut package = String::new();
    for child in root.children().filter(|node| node.is_element()) {
        build_node(
            &child,
            None,
            0,
            0,
            &mut nodes,
            &mut width,
            &mut height,
            &mut package,
        );
    }
    Ok(Parsed {
        nodes,
        rotation,
        width,
        height,
        package,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_node(
    node: &roxmltree::Node<'_, '_>,
    parent: Option<usize>,
    depth: usize,
    index: usize,
    nodes: &mut Vec<UiNode>,
    width: &mut u32,
    height: &mut u32,
    package: &mut String,
) {
    let id = nodes.len();
    let bounds = parse_bounds(node.attribute("bounds").unwrap_or(""));
    let node_package = node.attribute("package").unwrap_or("").to_string();
    if package.is_empty() && !node_package.is_empty() {
        *package = node_package.clone();
    }
    if bounds[2] > 0 {
        *width = (*width).max(bounds[2] as u32);
    }
    if bounds[3] > 0 {
        *height = (*height).max(bounds[3] as u32);
    }
    let class = node.attribute("class").unwrap_or("").to_string();
    let children: Vec<_> = node.children().filter(|child| child.is_element()).collect();
    let child_count = children.len();
    let editable = attr_bool(node, "editable") || is_editable(&class);
    nodes.push(UiNode {
        id,
        parent,
        depth,
        index,
        text: node.attribute("text").unwrap_or("").to_string(),
        desc: node.attribute("content-desc").unwrap_or("").to_string(),
        rid: node.attribute("resource-id").unwrap_or("").to_string(),
        class,
        package: node_package,
        bounds,
        clickable: attr_bool(node, "clickable"),
        long_clickable: attr_bool(node, "long-clickable"),
        scrollable: attr_bool(node, "scrollable"),
        checkable: attr_bool(node, "checkable"),
        checked: attr_bool(node, "checked"),
        enabled: attr_bool_default(node, "enabled", true),
        focusable: attr_bool(node, "focusable"),
        focused: attr_bool(node, "focused"),
        selected: attr_bool(node, "selected"),
        password: attr_bool(node, "password"),
        editable,
        child_count,
    });
    for (child_index, child) in children.iter().enumerate() {
        build_node(
            child,
            Some(id),
            depth + 1,
            child_index,
            nodes,
            width,
            height,
            package,
        );
    }
}

pub fn parse_bounds(value: &str) -> [i32; 4] {
    let mut numbers = [0i32; 4];
    let mut index = 0;
    let mut current = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() || character == '-' {
            current.push(character);
        } else if !current.is_empty() {
            if index < 4 {
                numbers[index] = current.parse().unwrap_or(0);
                index += 1;
            }
            current.clear();
        }
    }
    if index < 4 && !current.is_empty() {
        numbers[index] = current.parse().unwrap_or(0);
    }
    numbers
}

fn attr_bool(node: &roxmltree::Node<'_, '_>, name: &str) -> bool {
    attr_bool_default(node, name, false)
}

fn attr_bool_default(node: &roxmltree::Node<'_, '_>, name: &str, default: bool) -> bool {
    node.attribute(name)
        .map(|value| value == "true")
        .unwrap_or(default)
}

fn is_editable(class: &str) -> bool {
    class.contains("EditText")
        || class.contains("AutoCompleteTextView")
        || class.contains("SearchView")
        || class.contains("WebView")
}

pub fn node_json(node: &UiNode) -> Value {
    node.json()
}

pub fn dump_output(tree: &UiTree, max_nodes: usize, max_depth: usize, include_all: bool) -> Value {
    let selected = select_nodes(tree, max_nodes, max_depth, include_all);
    let returned = selected.len();
    let nodes: Vec<Value> = selected.iter().map(|node| node.json()).collect();
    let focused = tree
        .nodes
        .iter()
        .find(|node| node.focused && node.visible())
        .map(UiNode::json);
    json!({
        "rotation": tree.rotation,
        "width": tree.width,
        "height": tree.height,
        "package": tree.package,
        "focused": focused,
        "nodes": nodes,
        "total_nodes": tree.nodes.len(),
        "returned_nodes": returned,
        "truncated": returned < tree.nodes.iter().filter(|node| node.visible()).count(),
        "dump_ms": tree.dump_ms,
        "xml_bytes": tree.xml_bytes,
        "source": tree.source,
        "captured_at_ms": now_ms().saturating_sub(tree.captured_at.elapsed().as_millis().try_into().unwrap_or(0)),
    })
}

fn select_nodes(
    tree: &UiTree,
    max_nodes: usize,
    max_depth: usize,
    include_all: bool,
) -> Vec<&UiNode> {
    let mut keep = HashSet::new();
    if include_all {
        for node in &tree.nodes {
            if node.visible() && node.depth <= max_depth {
                keep.insert(node.id);
            }
        }
    } else {
        for node in &tree.nodes {
            if node.depth > max_depth {
                continue;
            }
            if node.interesting() {
                keep.insert(node.id);
                let mut parent = node.parent;
                while let Some(parent_id) = parent {
                    if !keep.insert(parent_id) {
                        break;
                    }
                    parent = tree.nodes.get(parent_id).and_then(|node| node.parent);
                }
            }
        }
    }
    let mut selected: Vec<&UiNode> = tree
        .nodes
        .iter()
        .filter(|node| keep.contains(&node.id) && node.visible())
        .collect();
    if selected.len() > max_nodes {
        selected.truncate(max_nodes);
    }
    selected
}

pub fn find_nodes<'a>(
    tree: &'a UiTree,
    selector: &Selector,
    limit: usize,
    include_invisible: bool,
) -> AgentResult<Vec<&'a UiNode>> {
    let compiled = selector.compile()?;
    let mut matches = Vec::new();
    for node in &tree.nodes {
        if !include_invisible && !node.visible() {
            continue;
        }
        if compiled.matches(node) {
            matches.push(node);
            if matches.len() >= limit {
                break;
            }
        }
    }
    Ok(matches)
}

pub fn find_args(
    selector: &Selector,
    limit: usize,
    fresh: bool,
    include_invisible: bool,
) -> AgentResult<Value> {
    if limit == 0 || limit > 200 {
        return Err(AgentError::invalid("limit must be in range 1..=200"));
    }
    let tree = tree(fresh)?;
    let matches = find_nodes(&tree, selector, limit, include_invisible)?;
    let nodes: Vec<Value> = matches.iter().map(|node| node.json()).collect();
    Ok(json!({
        "count": nodes.len(),
        "nodes": nodes,
        "package": tree.package,
        "rotation": tree.rotation,
        "width": tree.width,
        "height": tree.height,
        "dump_ms": tree.dump_ms,
        "captured_at_ms": now_ms().saturating_sub(tree.captured_at.elapsed().as_millis().try_into().unwrap_or(0)),
    }))
}

pub fn dump_args(
    max_nodes: usize,
    max_depth: usize,
    include_all: bool,
    fresh: bool,
) -> AgentResult<Value> {
    if !(1..=2000).contains(&max_nodes) {
        return Err(AgentError::invalid("max_nodes must be in range 1..=2000"));
    }
    if !(1..=200).contains(&max_depth) {
        return Err(AgentError::invalid("max_depth must be in range 1..=200"));
    }
    let tree = tree(fresh)?;
    Ok(dump_output(&tree, max_nodes, max_depth, include_all))
}

fn input(args: &[&str], timeout_ms: u64) -> AgentResult<String> {
    let output = run("/system/bin/input", args, Duration::from_millis(timeout_ms))?;
    require_success(output, "input")?;
    Ok(String::new())
}

fn tap(x: i32, y: i32) -> AgentResult<()> {
    if super::ui_helper::click(x, y).is_ok() {
        return Ok(());
    }
    input(&["tap", &x.to_string(), &y.to_string()], 10_000)?;
    Ok(())
}

fn long_press(x: i32, y: i32, duration_ms: u64) -> AgentResult<()> {
    if super::ui_helper::long_press(x, y, duration_ms).is_ok() {
        return Ok(());
    }
    let duration = duration_ms.clamp(400, 20_000).to_string();
    input(
        &[
            "swipe",
            &x.to_string(),
            &y.to_string(),
            &x.to_string(),
            &y.to_string(),
            &duration,
        ],
        15_000,
    )?;
    Ok(())
}

fn swipe(x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u64) -> AgentResult<()> {
    if super::ui_helper::swipe(x1, y1, x2, y2, duration_ms).is_ok() {
        return Ok(());
    }
    let duration = duration_ms.clamp(10, 60_000).to_string();
    input(
        &[
            "swipe",
            &x1.to_string(),
            &y1.to_string(),
            &x2.to_string(),
            &y2.to_string(),
            &duration,
        ],
        20_000,
    )?;
    Ok(())
}

fn key_event(key: &str, long_press: bool) -> AgentResult<()> {
    if !long_press
        && let Ok(code) = key.parse::<i32>()
        && super::ui_helper::key(code).is_ok()
    {
        return Ok(());
    }
    if long_press {
        input(&["keyevent", "--longpress", key], 10_000)?;
    } else {
        input(&["keyevent", key], 10_000)?;
    }
    Ok(())
}

fn sleep_ms(ms: u64) {
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms.min(30_000)));
    }
}

fn clickable_ancestor<'a>(tree: &'a UiTree, node: &UiNode) -> Option<&'a UiNode> {
    let screen_area = (tree.width as i64) * (tree.height as i64);
    let mut parent = node.parent;
    while let Some(parent_id) = parent {
        let candidate = tree.nodes.get(parent_id)?;
        let area = (candidate.width() as i64) * (candidate.height() as i64);
        if candidate.clickable
            && candidate.visible()
            && (screen_area <= 0 || area <= screen_area / 2)
        {
            return Some(candidate);
        }
        parent = candidate.parent;
    }
    None
}

pub struct ClickArgs {
    pub selector: Option<Selector>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub index: usize,
    pub long: bool,
    pub double: bool,
    pub duration_ms: u64,
    pub wait_after_ms: u64,
    pub find_timeout_ms: u64,
    pub fresh: bool,
    pub verify: Option<Selector>,
    pub verify_timeout_ms: u64,
}

pub fn click(args: ClickArgs) -> AgentResult<Value> {
    let (target, tree) = resolve_target(
        args.selector.as_ref(),
        args.x,
        args.y,
        args.index,
        args.fresh,
        args.find_timeout_ms,
    )?;
    // Text labels are usually children of the clickable row.  Tapping the
    // label's center often still works, but walking up to the nearest
    // reasonably-sized clickable ancestor is more reliable with Compose,
    // RecyclerView and web-based UIs.
    let clicked = if target.clickable || target.id == usize::MAX {
        target.clone()
    } else {
        clickable_ancestor(&tree, &target)
            .cloned()
            .unwrap_or_else(|| target.clone())
    };
    let (x, y) = clicked.center();
    if !(0..=20_000).contains(&x) || !(0..=20_000).contains(&y) {
        return Err(AgentError::invalid("target center is outside the display"));
    }
    if args.double {
        tap(x, y)?;
        std::thread::sleep(Duration::from_millis(80));
        tap(x, y)?;
    } else if args.long {
        long_press(x, y, args.duration_ms.max(700))?;
    } else {
        tap(x, y)?;
    }
    invalidate_cache();
    sleep_ms(args.wait_after_ms);
    let mut result = json!({
        "action": if args.double { "double_tap" } else if args.long { "long_press" } else { "tap" },
        "x": x,
        "y": y,
        "node": target.json(),
        "clicked": clicked.json(),
        "package": tree.package,
        "rotation": tree.rotation,
    });
    if let Some(verify) = args.verify.as_ref() {
        let verified = wait_for(verify, "present", args.verify_timeout_ms, 300)?;
        result["verified"] = json!(verified.found);
        result["verify"] = verified.value;
    }
    Ok(result)
}

struct WaitResult {
    found: bool,
    value: Value,
}

fn wait_for(
    selector: &Selector,
    state: &str,
    timeout_ms: u64,
    interval_ms: u64,
) -> AgentResult<WaitResult> {
    if timeout_ms > 120_000 {
        return Err(AgentError::invalid("timeout_ms must be <= 120000"));
    }
    let interval = interval_ms.clamp(100, 5_000);
    let started = Instant::now();
    let deadline = started + Duration::from_millis(timeout_ms);
    let mut attempts = 0u64;
    loop {
        attempts += 1;
        let tree = tree(true)?;
        let compiled = selector.compile()?;
        let found = tree
            .nodes
            .iter()
            .find(|node| node.visible() && compiled.matches(node));
        let matched = match state {
            "present" => found.is_some(),
            "absent" => found.is_none(),
            other => {
                return Err(AgentError::invalid(format!(
                    "state must be present or absent, got {other:?}"
                )));
            }
        };
        if matched {
            return Ok(WaitResult {
                found: true,
                value: json!({
                    "state": state,
                    "attempts": attempts,
                    "elapsed_ms": started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                    "node": found.map(UiNode::json),
                    "package": tree.package,
                }),
            });
        }
        if Instant::now() >= deadline {
            return Ok(WaitResult {
                found: false,
                value: json!({
                    "state": state,
                    "attempts": attempts,
                    "elapsed_ms": started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                    "node": Value::Null,
                    "package": tree.package,
                }),
            });
        }
        sleep_ms(
            interval.min(
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis() as u64,
            ),
        );
    }
}

pub fn wait_args(
    selector: &Selector,
    state: &str,
    timeout_ms: u64,
    interval_ms: u64,
) -> AgentResult<Value> {
    if selector.is_empty() {
        return Err(AgentError::invalid(
            "selector must contain at least one constraint",
        ));
    }
    let result = wait_for(selector, state, timeout_ms, interval_ms)?;
    Ok(result.value)
}

fn resolve_target<'a>(
    selector: Option<&Selector>,
    x: Option<i32>,
    y: Option<i32>,
    index: usize,
    fresh: bool,
    timeout_ms: u64,
) -> AgentResult<(UiNode, UiTree)> {
    if let (Some(x), Some(y)) = (x, y) {
        if !(0..=20_000).contains(&x) || !(0..=20_000).contains(&y) {
            return Err(AgentError::invalid("x and y must be in range 0..=20000"));
        }
        let tree = tree(fresh)?;
        let node = UiNode {
            id: usize::MAX,
            parent: None,
            depth: 0,
            index: 0,
            text: String::new(),
            desc: String::new(),
            rid: String::new(),
            class: String::new(),
            package: tree.package.clone(),
            bounds: [x, y, x + 1, y + 1],
            clickable: false,
            long_clickable: false,
            scrollable: false,
            checkable: false,
            checked: false,
            enabled: true,
            focusable: false,
            focused: false,
            selected: false,
            password: false,
            editable: false,
            child_count: 0,
        };
        return Ok((node, tree));
    }
    let selector = selector
        .ok_or_else(|| AgentError::invalid("either selector or both x and y must be provided"))?;
    if selector.is_empty() {
        return Err(AgentError::invalid(
            "selector must contain at least one constraint",
        ));
    }
    let timeout = timeout_ms.min(60_000);
    let started = Instant::now();
    let deadline = started + Duration::from_millis(timeout);
    loop {
        let tree = tree(fresh && started.elapsed() > Duration::from_millis(50))?;
        let matches = find_nodes(&tree, selector, index.saturating_add(1), false)?;
        if let Some(node) = matches.get(index) {
            return Ok(((*node).clone(), tree));
        }
        if Instant::now() >= deadline {
            return Err(AgentError::command(format!(
                "no control matched the selector (index {index}) after {timeout} ms"
            )));
        }
        sleep_ms(250);
    }
}

fn dummy_node(package: &str) -> UiNode {
    UiNode {
        id: usize::MAX,
        parent: None,
        depth: 0,
        index: 0,
        text: String::new(),
        desc: String::new(),
        rid: String::new(),
        class: String::new(),
        package: package.to_string(),
        bounds: [0, 0, 1, 1],
        clickable: false,
        long_clickable: false,
        scrollable: false,
        checkable: false,
        checked: false,
        enabled: true,
        focusable: true,
        focused: true,
        selected: false,
        password: false,
        editable: true,
        child_count: 0,
    }
}

pub struct SetTextArgs {
    pub selector: Option<Selector>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub text: String,
    pub clear: bool,
    pub submit: bool,
    pub wait_after_ms: u64,
    pub fresh: bool,
}

pub fn set_text(args: SetTextArgs) -> AgentResult<Value> {
    if args.text.chars().count() > 4_000 {
        return Err(AgentError::invalid("text must not exceed 4000 characters"));
    }
    let has_explicit_target = args.selector.is_some() || (args.x.is_some() && args.y.is_some());
    let (target, tree) = if has_explicit_target {
        resolve_target(args.selector.as_ref(), args.x, args.y, 0, args.fresh, 3_000)?
    } else {
        let tree = tree(args.fresh)?;
        let target = tree
            .nodes
            .iter()
            .find(|node| node.focused && node.visible())
            .cloned()
            .unwrap_or_else(|| dummy_node(&tree.package));
        (target, tree)
    };

    // Fast path: the persistent UiAutomation sidecar can replace the text of a
    // node directly, including non-ASCII characters, without focusing the field
    // or synthesising key events.
    let base_text = tree
        .nodes
        .iter()
        .find(|node| {
            node.visible()
                && node.editable
                && ((!target.rid.is_empty() && node.rid == target.rid) || node.focused)
        })
        .map(|node| node.text.clone())
        .unwrap_or_else(|| target.text.clone());
    let desired = if args.clear {
        args.text.clone()
    } else {
        format!("{base_text}{}", args.text)
    };
    let mut helper_error = None;
    if super::ui_helper::ensure_started().is_ok() {
        let mut result = super::ui_helper::set_text(&desired, &target.rid, &target.text);
        if result.is_err() && has_explicit_target {
            let (x, y) = target.center();
            let _ = tap(x, y);
            sleep_ms(100);
            result = super::ui_helper::set_text(&desired, "", "");
        }
        if result.is_ok() {
            if args.submit {
                let _ = super::ui_helper::key(66);
            }
            invalidate_cache();
            sleep_ms(args.wait_after_ms);
            return Ok(json!({
                "action": "set_text",
                "method": "uiautomation",
                "text": args.text,
                "length": args.text.chars().count(),
                "target": target.json(),
                "package": tree.package,
                "cleared": args.clear,
                "submitted": args.submit,
            }));
        }
        helper_error = result.err().map(|error| error.to_string());
    }

    if !args.text.is_ascii() {
        return Err(AgentError::unsupported(format!(
            "non-ASCII text requires the UiAutomation sidecar, which is unavailable: {}",
            helper_error.unwrap_or_else(|| format!("see {}", super::ui_helper::log_path()))
        )));
    }
    if has_explicit_target {
        let (x, y) = target.center();
        tap(x, y)?;
        sleep_ms(120);
    }
    if args.clear {
        // Ctrl+A then Del clears most text fields quickly.  Fall back to
        // repeated delete key events when the combination is unsupported.
        let combo = run(
            "/system/bin/input",
            &["keycombination", "-t", "60", "113", "29"],
            Duration::from_secs(5),
        )?;
        if combo.ok() {
            let _ = input(&["keyevent", "67"], 5_000);
        } else {
            let length = target.text.chars().count().min(200) as u64;
            for _ in 0..length {
                let _ = input(&["keyevent", "67"], 5_000);
            }
        }
    }
    input(&["keyevent", "123"], 5_000)?; // KEYCODE_MOVE_END
    let mut parts = args.text.split('\n');
    if let Some(first) = parts.next()
        && !first.is_empty()
    {
        input(&["text", &first.replace(' ', "%s")], 20_000)?;
    }
    for part in parts {
        input(&["keyevent", "66"], 5_000)?;
        if !part.is_empty() {
            input(&["text", &part.replace(' ', "%s")], 20_000)?;
        }
    }
    if args.submit {
        input(&["keyevent", "66"], 5_000)?;
    }
    invalidate_cache();
    sleep_ms(args.wait_after_ms);
    Ok(json!({
        "action": "set_text",
        "method": "input",
        "text": args.text,
        "length": args.text.chars().count(),
        "target": target.json(),
        "package": tree.package,
        "cleared": args.clear,
        "submitted": args.submit,
        "fallback_reason": helper_error,
    }))
}

pub struct ScrollArgs {
    pub selector: Option<Selector>,
    pub direction: String,
    pub percent: u32,
    pub duration_ms: u64,
    pub until: Option<Selector>,
    pub max_swipes: u32,
    pub wait_after_ms: u64,
    pub fresh: bool,
}

pub fn scroll(args: ScrollArgs) -> AgentResult<Value> {
    let direction = match args.direction.as_str() {
        "up" | "down" | "left" | "right" => args.direction.clone(),
        other => {
            return Err(AgentError::invalid(format!(
                "direction must be up, down, left or right (got {other:?})"
            )));
        }
    };
    let percent = args.percent.clamp(10, 90);
    let max_swipes = if args.until.is_some() {
        args.max_swipes.clamp(1, 30)
    } else {
        1
    };
    let tree = tree(args.fresh)?;
    let rect = if let Some(selector) = args.selector.as_ref() {
        let compiled = selector.compile()?;
        tree.nodes
            .iter()
            .find(|node| node.visible() && compiled.matches(node))
            .map(|node| node.bounds)
            .ok_or_else(|| AgentError::command("scroll target control was not found"))?
    } else {
        [0, 0, tree.width as i32, tree.height as i32]
    };
    let (start, end) = scroll_points(rect, &direction, percent)?;
    let mut swipes = 0u32;
    let mut found = Value::Null;
    let mut found_bool = false;
    for _ in 0..max_swipes {
        swipe(start.0, start.1, end.0, end.1, args.duration_ms)?;
        swipes += 1;
        invalidate_cache();
        sleep_ms(args.wait_after_ms.max(200));
        if let Some(until) = args.until.as_ref() {
            let result = wait_for(until, "present", 1_500, 200)?;
            if result.found {
                found = result.value;
                found_bool = true;
                break;
            }
        }
    }
    Ok(json!({
        "action": "scroll",
        "direction": direction,
        "swipes": swipes,
        "found": found_bool,
        "match": found,
        "from": [start.0, start.1],
        "to": [end.0, end.1],
    }))
}

fn scroll_points(
    rect: [i32; 4],
    direction: &str,
    percent: u32,
) -> AgentResult<((i32, i32), (i32, i32))> {
    let width = rect[2] - rect[0];
    let height = rect[3] - rect[1];
    if width <= 0 || height <= 0 {
        return Err(AgentError::invalid("scroll region is empty"));
    }
    let x = rect[0] + width / 2;
    let y = rect[1] + height / 2;
    let distance_x = (width as i64 * percent as i64 / 100) as i32;
    let distance_y = (height as i64 * percent as i64 / 100) as i32;
    let (start, end) = match direction {
        "up" => ((x, y + distance_y / 2), (x, y - distance_y / 2)),
        "down" => ((x, y - distance_y / 2), (x, y + distance_y / 2)),
        "left" => ((x + distance_x / 2, y), (x - distance_x / 2, y)),
        _ => ((x - distance_x / 2, y), (x + distance_x / 2, y)),
    };
    Ok((start, end))
}

pub struct SwipeArgs {
    pub from: (i32, i32),
    pub to: (i32, i32),
    pub duration_ms: u64,
    pub wait_after_ms: u64,
}

pub fn swipe_args(args: SwipeArgs) -> AgentResult<Value> {
    for value in [args.from.0, args.from.1, args.to.0, args.to.1] {
        if !(0..=20_000).contains(&value) {
            return Err(AgentError::invalid(
                "coordinates must be in range 0..=20000",
            ));
        }
    }
    if args.from == args.to {
        return Err(AgentError::invalid("from and to must differ"));
    }
    swipe(
        args.from.0,
        args.from.1,
        args.to.0,
        args.to.1,
        args.duration_ms,
    )?;
    invalidate_cache();
    sleep_ms(args.wait_after_ms);
    Ok(json!({
        "action": "swipe",
        "from": [args.from.0, args.from.1],
        "to": [args.to.0, args.to.1],
        "duration_ms": args.duration_ms.clamp(10, 60_000),
    }))
}

pub fn press(key: &str, repeat: u32, long_press: bool) -> AgentResult<Value> {
    let repeat = repeat.clamp(1, 50);
    let key = normalize_key(key)?;
    for _ in 0..repeat {
        key_event(&key, long_press)?;
    }
    invalidate_cache();
    Ok(json!({"action": "keyevent", "key": key, "repeat": repeat, "long_press": long_press}))
}

fn normalize_key(key: &str) -> AgentResult<String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(AgentError::invalid("key must not be empty"));
    }
    if trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        let code = trimmed
            .parse::<u32>()
            .map_err(|_| AgentError::invalid("invalid keycode"))?;
        if code > 300 {
            return Err(AgentError::invalid("keycode must be in range 0..=300"));
        }
        return Ok(code.to_string());
    }
    let upper = trimmed.to_ascii_uppercase();
    let upper = upper.strip_prefix("KEYCODE_").unwrap_or(&upper);
    let code = match upper {
        "BACK" => 4,
        "HOME" => 3,
        "RECENTS" | "APP_SWITCH" => 187,
        "MENU" => 82,
        "ENTER" => 66,
        "DEL" | "DELETE" => 67,
        "FORWARD_DEL" => 112,
        "TAB" => 61,
        "ESCAPE" => 111,
        "SPACE" => 62,
        "UP" => 19,
        "DOWN" => 20,
        "LEFT" => 21,
        "RIGHT" => 22,
        "VOLUME_UP" => 24,
        "VOLUME_DOWN" => 25,
        "POWER" => 26,
        "CAMERA" => 27,
        "NOTIFICATION" => 83,
        "SEARCH" => 84,
        "PLAY_PAUSE" => 85,
        "MEDIA_NEXT" => 87,
        "MEDIA_PREVIOUS" => 88,
        "MOVE_HOME" => 122,
        "MOVE_END" => 123,
        "PAGE_UP" => 92,
        "PAGE_DOWN" => 93,
        "WAKEUP" => 224,
        "SLEEP" => 223,
        "PASTE" => 279,
        "COPY" => 278,
        "CUT" => 277,
        "SELECT_ALL" => 234,
        _ => {
            return Err(AgentError::invalid(format!(
                "unknown key name {trimmed:?}; pass a numeric Android keycode instead"
            )));
        }
    };
    Ok(code.to_string())
}

pub fn global(action: &str) -> AgentResult<Value> {
    let (program, args, wait): (&str, Vec<&str>, u64) = match action {
        "back" => ("/system/bin/input", vec!["keyevent", "4"], 0),
        "home" => ("/system/bin/input", vec!["keyevent", "3"], 250),
        "recents" => ("/system/bin/input", vec!["keyevent", "187"], 250),
        "menu" => ("/system/bin/input", vec!["keyevent", "82"], 0),
        "notifications" => (
            "/system/bin/cmd",
            vec!["statusbar", "expand-notifications"],
            300,
        ),
        "quick_settings" => ("/system/bin/cmd", vec!["statusbar", "expand-settings"], 300),
        "collapse" => ("/system/bin/cmd", vec!["statusbar", "collapse"], 200),
        "wake" => ("/system/bin/input", vec!["keyevent", "224"], 200),
        "sleep" => ("/system/bin/input", vec!["keyevent", "223"], 200),
        "power" => ("/system/bin/input", vec!["keyevent", "26"], 300),
        "lock" => ("/system/bin/input", vec!["keyevent", "26"], 300),
        "unlock" => ("/system/bin/input", vec!["keyevent", "82"], 300),
        "rotate" => ("/system/bin/input", vec!["keyevent", "26"], 0),
        other => {
            return Err(AgentError::invalid(format!(
                "unknown global action {other:?}; use back, home, recents, notifications, quick_settings, collapse, wake, sleep, power, lock, unlock"
            )));
        }
    };
    if program == "/system/bin/input"
        && let Some(code) = args.get(1).and_then(|value| value.parse::<i32>().ok())
        && super::ui_helper::key(code).is_ok()
    {
        invalidate_cache();
        sleep_ms(wait);
        return Ok(json!({"action": action, "ok": true, "method": "uiautomation"}));
    }
    let output = run(program, &args, Duration::from_secs(10))?;
    require_success(output, action)?;
    invalidate_cache();
    sleep_ms(wait);
    Ok(json!({"action": action, "ok": true, "method": "input"}))
}
