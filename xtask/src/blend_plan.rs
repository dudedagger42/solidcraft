//! `cargo xtask blend-plan [--print]`: the blend track's two grep gates and its corner list
//! (`blend-track/DESIGN.md` 2.10 invariants 5 and 7, 1.5). Each is an allow-list that only
//! shrinks: the check fails on a site the list does not name and on a listed site that is gone.
//!
//! - Invariant 5, [`CONSUMERS`]: every consumer reads `Piece` and `Event` only. A function outside
//!   `blend/plan/produce/` and `blend/plan/build.rs` that uses a mechanism's own value is a site:
//!   `rolled_faces`, `rolled_edges`, `rollover_proof` (a field, a method, a struct field or a
//!   variable of that name), the paths `FilletGeomType::TangentRollover`,
//!   `FilletGeomType::CliffRollover`, `FilletEdgeType::OnEdge`, `FilletEdgeType::OnExtendEdge`,
//!   and `.solver` / `.geom` in a file under `blend/plan/` (where the field is a `Piece`'s; the old
//!   mechanism's own `.solver` and `.geom` are not `Piece`s). Read from the non-test Rust of the crates
//!   under `solidcore/crates`, the goldens harness excepted. Empty after BT-58.
//! - Invariant 7, [`LAYER`]: nothing above the session matches a blend error to try another
//!   construction. A function of the module trees of [`LAYER_FILES`] and of the files
//!   `crates/kernel/src/blend*.rs` is a site by one of these patterns: a call of a `*_in_turns`
//!   driver, `set_roll_over_pass`, `roll_over`, `with_largest_fit`, `largest_that_fits` or
//!   `largest_that_fits_within`; the `.roll_overs` field (`Stopped::roll_overs`); or `retry`: it
//!   builds again after an `Err`, that is, either a build ([`is_build`]: a blend, a boolean or a
//!   pass) sits in an `Err` arm, in the body of an `if` whose condition tests an `Err`, or in an
//!   `.or_else(..)` handler, or the function tests an `Err` anywhere (an `Err(..)` pattern,
//!   `matches!` with one, `.is_err()`, `.is_ok()`, `.or_else(..)`) and calls two or more of
//!   [`BUILD_NAMES`] (the ops passes and their drivers).
//!   Known looseness: any `Err` pattern counts, so a plain `Err(e) => return Err(e)` plus two
//!   builds is a site. Empty after BT-55.
//! - [`LEGACY`]: the corners still built by an old corner or not built at all (1.5), one line per
//!   `<FilletCornerKind>/<SetbackDecline>` pair that still occurs and one per `Unbuilt/<variant>`.
//!   The census (BT-16) says which occur; this check keeps the names real and the list sorted.
//!
//! A site is `<path>:<function>`, the enclosing inline modules, impl type and function joined by
//! `::`; its line is `<site> <pattern>, <pattern>`, sorted (the kernel rig's known-failing format).
//! It is by name, not by type, and a nested function or closure counts toward the function it
//! sits in. `--print` writes the current sites of the two gates in the lists' format.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};

use crate::mesh_decisions::{module_files, relative, test_only, type_name};

pub const CONSUMERS: &str = "xtask/blend-plan/consumers.txt";
pub const LAYER: &str = "xtask/blend-plan/layer.txt";
pub const LEGACY: &str = "xtask/blend-plan/legacy-corners.txt";

const CRATES_DIR: &str = "solidcore/crates";
const SKIPPED_CRATES: &[&str] = &["goldens"];
const PLAN_DIR: &str = "solidcore/crates/solidcore-blend/src/blend/plan";
const PRODUCERS: &[&str] = &["produce/", "produce.rs", "build.rs"];

const ROLLED: &[&str] = &["rolled_faces", "rolled_edges", "rollover_proof"];
const MECHANISM_PATHS: &[(&str, &str)] =
    &[("FilletGeomType", "TangentRollover"), ("FilletGeomType", "CliffRollover"), ("FilletEdgeType", "OnEdge"), ("FilletEdgeType", "OnExtendEdge")];

/// The files whose module trees the layer gate reads, and the directories whose `blend*.rs`
/// files it reads (DESIGN 2.10: `crates/kernel/src/blend*.rs`).
pub const LAYER_FILES: &[&str] = &["solidcore/crates/solidcore-ops/src/blend.rs", "crates/smlib/src/core/blend.rs"];
/// Read as one file: its submodules are the document's other features.
pub const LAYER_ALONE: &[&str] = &["crates/doc/src/eval.rs"];
pub const LAYER_GLOBS: &[&str] = &["crates/kernel/src"];

const BUILD_NAMES: &[&str] = &[
    "blend_impl",
    "blend_impl_in",
    "blend_on_body",
    "blend_session",
    "blended_within",
    "chain_alone",
    "concave_overflow_round",
    "moved_faces_fill",
    "or_carried_on",
    "over_body_alone",
    "pass",
    "pass_on",
    "pass_or_refuse",
    "pass_turning_seams",
    "slab_fill",
    "taper",
];

const BOOLEANS: &[&str] = &["boolean", "union_all", "union_apart"];

/// Whether a call builds a blend, runs a boolean or runs a pass again: `fillet*` and `chamfer*`
/// (the kernel's and the application's blends) and [`BUILD_NAMES`].
fn is_build(name: &str) -> bool {
    name.starts_with("fillet") || name.starts_with("chamfer") || BUILD_NAMES.contains(&name) || BOOLEANS.contains(&name)
}

#[derive(Clone, Copy, PartialEq)]
enum Gate {
    Consumers { plan_file: bool },
    Layer,
}

type Sites = BTreeMap<String, BTreeSet<String>>;

#[derive(Default)]
struct Facts {
    err_test: bool,
    builds: usize,
}

struct Finder {
    gate: Gate,
    scope: Vec<String>,
    found: Sites,
    facts: BTreeMap<String, Facts>,
    /// How many `Err` arms, `if` bodies on an `Err` test and `.or_else` handlers the visit is in.
    err_depth: usize,
}

impl Finder {
    fn site(&self) -> String {
        if self.scope.is_empty() { "<module>".to_owned() } else { self.scope.join("::") }
    }

    fn note(&mut self, pattern: impl Into<String>) {
        let site = self.site();
        self.found.entry(site).or_default().insert(pattern.into());
    }

    fn scoped(&mut self, name: String, f: impl FnOnce(&mut Self)) {
        self.scope.push(name);
        f(self);
        self.scope.pop();
    }

    fn named(&mut self, name: &str) {
        if self.gate != Gate::Layer && ROLLED.contains(&name) {
            self.note(name);
        }
    }

    fn field(&mut self, name: &str) {
        match self.gate {
            Gate::Consumers { plan_file } => {
                self.named(name);
                if plan_file && matches!(name, "solver" | "geom") {
                    self.note(format!(".{name}"));
                }
            }
            Gate::Layer => {
                if name == "roll_overs" {
                    self.note(".roll_overs");
                }
            }
        }
    }

    fn call(&mut self, name: &str) {
        if self.gate != Gate::Layer {
            return;
        }
        if name.ends_with("_in_turns")
            || matches!(name, "set_roll_over_pass" | "roll_over" | "with_largest_fit" | "largest_that_fits" | "largest_that_fits_within")
        {
            self.note(format!("{name}()"));
        }
        if is_build(name) {
            if self.err_depth > 0 {
                self.note("retry");
            }
        }
        if BUILD_NAMES.contains(&name) {
            let site = self.site();
            self.facts.entry(site).or_default().builds += 1;
        }
    }

    fn err_test(&mut self) {
        if self.gate == Gate::Layer {
            let site = self.site();
            self.facts.entry(site).or_default().err_test = true;
        }
    }

    fn macro_args(&mut self, mac: &syn::Macro) {
        if mac.path.is_ident("matches")
            && let Ok((expr, pat, guard)) = mac.parse_body_with(matches_args)
        {
            self.visit_expr(&expr);
            self.visit_pat(&pat);
            if let Some(guard) = &guard {
                self.visit_expr(guard);
            }
            return;
        }
        let parser = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        if let Ok(args) = mac.parse_body_with(parser) {
            for e in &args {
                self.visit_expr(e);
            }
        } else if let Ok(block) = mac.parse_body_with(syn::Block::parse_within) {
            for s in &block {
                self.visit_stmt(s);
            }
        }
    }

    fn finish(mut self) -> Sites {
        for (site, facts) in std::mem::take(&mut self.facts) {
            if facts.err_test && facts.builds >= 2 {
                self.found.entry(site).or_default().insert("retry".to_owned());
            }
        }
        self.found
    }
}

/// The arguments of `matches!(expr, pat if guard)`.
fn matches_args(input: syn::parse::ParseStream) -> syn::Result<(syn::Expr, syn::Pat, Option<syn::Expr>)> {
    let expr: syn::Expr = input.parse()?;
    input.parse::<syn::Token![,]>()?;
    let pat = syn::Pat::parse_multi_with_leading_vert(input)?;
    let guard = if input.peek(syn::Token![if]) {
        input.parse::<syn::Token![if]>()?;
        Some(input.parse::<syn::Expr>()?)
    } else {
        None
    };
    if input.peek(syn::Token![,]) {
        input.parse::<syn::Token![,]>()?;
    }
    Ok((expr, pat, guard))
}

/// Whether a pattern or an expression tests an `Err`: an `Err(..)` pattern, `.is_err()`,
/// `.is_ok()`, `.or_else(..)`, in a `matches!` too.
#[derive(Default)]
struct ErrProbe(bool);

impl<'ast> Visit<'ast> for ErrProbe {
    fn visit_pat_tuple_struct(&mut self, p: &'ast syn::PatTupleStruct) {
        self.0 |= p.path.segments.last().is_some_and(|s| s.ident == "Err");
        visit::visit_pat_tuple_struct(self, p);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        self.0 |= is_err_method(&e.method.to_string());
        visit::visit_expr_method_call(self, e);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("matches")
            && let Ok((expr, pat, guard)) = mac.parse_body_with(matches_args)
        {
            self.visit_expr(&expr);
            self.visit_pat(&pat);
            if let Some(guard) = &guard {
                self.visit_expr(guard);
            }
        }
    }
}

fn is_err_method(name: &str) -> bool {
    matches!(name, "is_err" | "is_ok" | "or_else")
}

fn tests_err(probe: impl FnOnce(&mut ErrProbe)) -> bool {
    let mut p = ErrProbe::default();
    probe(&mut p);
    p.0
}

impl<'ast> Visit<'ast> for Finder {
    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        if !test_only(&m.attrs) && m.content.is_some() {
            self.scoped(m.ident.to_string(), |f| visit::visit_item_mod(f, m));
        }
    }

    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        if !test_only(&i.attrs) {
            self.scoped(i.sig.ident.to_string(), |f| visit::visit_item_fn(f, i));
        }
    }

    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        if !test_only(&i.attrs) {
            self.scoped(type_name(&i.self_ty), |f| visit::visit_item_impl(f, i));
        }
    }

    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        if !test_only(&i.attrs) {
            self.scoped(i.sig.ident.to_string(), |f| visit::visit_impl_item_fn(f, i));
        }
    }

    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        if !test_only(&i.attrs) {
            self.scoped(i.ident.to_string(), |f| visit::visit_item_trait(f, i));
        }
    }

    fn visit_trait_item_fn(&mut self, i: &'ast syn::TraitItemFn) {
        if !test_only(&i.attrs) {
            self.scoped(i.sig.ident.to_string(), |f| visit::visit_trait_item_fn(f, i));
        }
    }

    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
        if !test_only(&i.attrs) {
            self.scoped(i.ident.to_string(), |f| visit::visit_item_const(f, i));
        }
    }

    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) {
        if !test_only(&i.attrs) {
            self.scoped(i.ident.to_string(), |f| visit::visit_item_static(f, i));
        }
    }

    fn visit_stmt(&mut self, s: &'ast syn::Stmt) {
        if let syn::Stmt::Local(l) = s
            && test_only(&l.attrs)
        {
            return;
        }
        visit::visit_stmt(self, s);
    }

    fn visit_expr_field(&mut self, e: &'ast syn::ExprField) {
        if let syn::Member::Named(name) = &e.member {
            self.field(&name.to_string());
        }
        visit::visit_expr_field(self, e);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let name = e.method.to_string();
        self.named(&name);
        self.call(&name);
        if is_err_method(&name) {
            self.err_test();
        }
        if name == "or_else" {
            self.visit_expr(&e.receiver);
            self.err_depth += 1;
            for a in &e.args {
                self.visit_expr(a);
            }
            self.err_depth -= 1;
        } else {
            visit::visit_expr_method_call(self, e);
        }
    }

    fn visit_arm(&mut self, a: &'ast syn::Arm) {
        self.visit_pat(&a.pat);
        if let Some((_, guard)) = &a.guard {
            self.visit_expr(guard);
        }
        let on_err = tests_err(|p| p.visit_pat(&a.pat));
        self.err_depth += usize::from(on_err);
        self.visit_expr(&a.body);
        self.err_depth -= usize::from(on_err);
    }

    fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
        self.visit_expr(&e.cond);
        let on_err = tests_err(|p| p.visit_expr(&e.cond));
        self.err_depth += usize::from(on_err);
        self.visit_block(&e.then_branch);
        self.err_depth -= usize::from(on_err);
        if let Some((_, other)) = &e.else_branch {
            self.visit_expr(other);
        }
    }

    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = e.func.as_ref()
            && let Some(last) = p.path.segments.last()
        {
            self.call(&last.ident.to_string());
        }
        visit::visit_expr_call(self, e);
    }

    fn visit_expr_path(&mut self, e: &'ast syn::ExprPath) {
        if e.qself.is_none()
            && let Some(ident) = e.path.get_ident()
        {
            self.named(&ident.to_string());
        }
        visit::visit_expr_path(self, e);
    }

    fn visit_field_value(&mut self, f: &'ast syn::FieldValue) {
        if let syn::Member::Named(name) = &f.member {
            self.named(&name.to_string());
        }
        visit::visit_field_value(self, f);
    }

    fn visit_field_pat(&mut self, f: &'ast syn::FieldPat) {
        if let syn::Member::Named(name) = &f.member {
            self.named(&name.to_string());
        }
        visit::visit_field_pat(self, f);
    }

    fn visit_pat_tuple_struct(&mut self, p: &'ast syn::PatTupleStruct) {
        if p.path.segments.last().is_some_and(|s| s.ident == "Err") {
            self.err_test();
        }
        visit::visit_pat_tuple_struct(self, p);
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        if matches!(self.gate, Gate::Consumers { .. }) {
            let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
            for pair in segs.windows(2) {
                if MECHANISM_PATHS.iter().any(|(t, v)| pair[0] == *t && pair[1] == *v) {
                    self.note(format!("{}::{}", pair[0], pair[1]));
                }
            }
        }
        visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.macro_args(mac);
        visit::visit_macro(self, mac);
    }
}

fn scan_file(ast: &syn::File, gate: Gate) -> Sites {
    let mut finder = Finder { gate, scope: Vec::new(), found: BTreeMap::new(), facts: BTreeMap::new(), err_depth: 0 };
    finder.visit_file(ast);
    finder.finish()
}

fn parse(file: &Path) -> Result<(syn::File, String), String> {
    let source = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let ast = syn::parse_file(&source).map_err(|e| format!("{}: cannot parse Rust source: {e}", file.display()))?;
    Ok((ast, source))
}

/// The files of every solidcore crate's module tree, tests left out.
fn crate_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let dir = root.join(CRATES_DIR);
    let mut crates: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("src/lib.rs").is_file() && !SKIPPED_CRATES.iter().any(|s| p.file_name().is_some_and(|n| n == *s)))
        .collect();
    crates.sort();
    let mut files = Vec::new();
    for c in crates {
        module_files(&c.join("src/lib.rs"), true, &mut files)?;
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn is_producer(rel: &str) -> bool {
    rel.strip_prefix(PLAN_DIR)
        .and_then(|r| r.strip_prefix('/'))
        .is_some_and(|r| PRODUCERS.iter().any(|p| r == *p || (p.ends_with('/') && r.starts_with(p))))
}

pub fn consumers(root: &Path) -> Result<Sites, String> {
    let files = crate_files(root)?;
    let parsed = crate::parallel::map(&files, |file| {
        let rel = relative(root, file);
        if is_producer(&rel) {
            return Ok(Sites::new());
        }
        let (ast, _) = parse(file)?;
        let plan_file = rel.starts_with(&format!("{PLAN_DIR}/"));
        Ok::<_, String>(scan_file(&ast, Gate::Consumers { plan_file }).into_iter().map(|(f, p)| (format!("{rel}:{f}"), p)).collect())
    })?;
    let mut found = Sites::new();
    for sites in parsed {
        found.extend(sites?);
    }
    Ok(found)
}

/// The layer gate's roots: [`LAYER_FILES`] and each `blend*.rs` of [`LAYER_GLOBS`], test files left out.
fn layer_roots(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for rel in LAYER_FILES {
        let file = root.join(rel);
        if !file.is_file() {
            return Err(format!("{rel} is a layer-gate file but does not exist: take it off LAYER_FILES in xtask/src/blend_plan.rs"));
        }
        roots.push(file);
    }
    for dir in LAYER_GLOBS {
        let path = root.join(dir);
        let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("blend") && n.ends_with(".rs") && !n.ends_with("_tests.rs"))
            })
            .collect();
        found.sort();
        roots.extend(found);
    }
    Ok(roots)
}

pub fn layer(root: &Path) -> Result<Sites, String> {
    let mut files = Vec::new();
    for file in layer_roots(root)? {
        module_files(&file, false, &mut files)?;
    }
    files.extend(LAYER_ALONE.iter().map(|rel| root.join(rel)));
    files.sort();
    files.dedup();
    let parsed = crate::parallel::map(&files, |file| {
        let (ast, _) = parse(file)?;
        let rel = relative(root, file);
        Ok::<_, String>(scan_file(&ast, Gate::Layer).into_iter().map(|(f, p)| (format!("{rel}:{f}"), p)).collect::<Sites>())
    })?;
    let mut found = Sites::new();
    for sites in parsed {
        found.extend(sites?);
    }
    Ok(found)
}

/// The listed sites and their patterns.
fn listed(text: &str) -> Result<BTreeMap<&str, BTreeSet<&str>>, String> {
    let mut out = BTreeMap::new();
    for (site, patterns) in crate::kernel_cases::known_failing(text)? {
        out.insert(site, patterns.split(',').map(str::trim).filter(|p| !p.is_empty()).collect());
    }
    Ok(out)
}

fn grade(name: &str, text: &str, found: &Sites, rule: &str) -> Result<String, String> {
    let listed = listed(text)?;
    let mut problems = Vec::new();
    for (site, patterns) in found {
        match listed.get(site.as_str()) {
            None => problems.push(format!("NEW: {site} ({}): {rule}", join(patterns.iter().map(String::as_str)))),
            Some(known) => {
                for p in patterns.iter().filter(|p| !known.contains(p.as_str())) {
                    problems.push(format!("NEW: {site} gains {p}: {rule}"));
                }
                for p in known.iter().filter(|p| !patterns.contains(**p)) {
                    problems.push(format!("FIXED: {site} no longer has {p}: remove it from its line"));
                }
            }
        }
    }
    for site in listed.keys().filter(|s| !found.contains_key(**s)) {
        problems.push(format!("FIXED: {site} is gone: remove its line"));
    }
    if problems.is_empty() {
        let patterns: usize = listed.values().map(BTreeSet::len).sum();
        Ok(format!("{name}: {} listed sites, {patterns} patterns; no new ones", listed.len()))
    } else {
        Err(format!("{} problem(s):\n  {}", problems.len(), problems.join("\n  ")))
    }
}

fn join<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

/// The list text for `found`, as `--print` writes it.
fn render(found: &Sites) -> String {
    found.iter().map(|(site, p)| format!("{site} {}\n", join(p.iter().map(String::as_str)))).collect()
}

const CONSUMERS_RULE: &str = "read the plan's `Piece` and `Event`, not a mechanism's own value (invariant 5)";
const LAYER_RULE: &str = "a blend refusal is not matched to try another construction; the session decides (invariant 7)";

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    if args.contains(&"--print") {
        println!("# {CONSUMERS}\n{}\n# {LAYER}\n{}", render(&consumers(root)?), render(&layer(root)?));
        return Ok(());
    }
    let mut failed = Vec::new();
    let read = |path: &str| std::fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"));
    let gates: [(&str, &str, Result<Sites, String>); 2] = [("consumers", CONSUMERS, consumers(root)), ("layer", LAYER, layer(root))];
    for (name, path, found) in gates {
        let rule = if name == "consumers" { CONSUMERS_RULE } else { LAYER_RULE };
        match found.and_then(|f| grade(name, &read(path)?, &f, rule)) {
            Ok(line) => println!("blend-plan {line}"),
            Err(e) => failed.push(format!("{path}: {e}")),
        }
    }
    match legacy(root, &read(LEGACY)?) {
        Ok(line) => println!("blend-plan {line}"),
        Err(e) => failed.push(format!("{LEGACY}: {e}")),
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
}

const CORNER_KINDS: &str = "solidcore/crates/solidcore-kernel/src/blend/ids.rs";
const CORNER_CLASS: &str = "solidcore/crates/solidcore-kernel/src/blend/blend_corner/class.rs";

/// The variant names of `enum_name` in `file`, `None` where the file is not there yet.
fn variants(root: &Path, file: &str, enum_name: &str) -> Result<Option<BTreeSet<String>>, String> {
    let path = root.join(file);
    if !path.is_file() {
        return Ok(None);
    }
    let (ast, _) = parse(&path)?;
    let found = ast.items.iter().find_map(|i| match i {
        syn::Item::Enum(e) if e.ident == enum_name => Some(e.variants.iter().map(|v| v.ident.to_string()).collect()),
        _ => None,
    });
    Ok(found)
}

/// The corner list: one line per `<FilletCornerKind>/<SetbackDecline>` pair (`-` for none) that
/// still occurs, and one per `Unbuilt/<variant>`; each names a variant that exists.
fn legacy(root: &Path, text: &str) -> Result<String, String> {
    let lines = crate::kernel_cases::known_failing(text)?;
    let kinds = variants(root, CORNER_KINDS, "FilletCornerKind")?.ok_or_else(|| format!("{CORNER_KINDS} is gone"))?;
    let declines = variants(root, CORNER_CLASS, "SetbackDecline")?;
    let unbuilt = variants(root, CORNER_CLASS, "Unbuilt")?;
    let mut problems = Vec::new();
    for (entry, _) in &lines {
        let Some((head, tail)) = entry.split_once('/') else {
            problems.push(format!("{entry}: write `<FilletCornerKind>/<SetbackDecline>` or `Unbuilt/<variant>`"));
            continue;
        };
        let known = |set: &Option<BTreeSet<String>>, name: &str| set.as_ref().is_none_or(|s| s.contains(name));
        if head == "Unbuilt" {
            if !known(&unbuilt, tail) {
                problems.push(format!("{entry}: `Unbuilt` has no variant {tail}"));
            }
        } else if !kinds.contains(head) {
            problems.push(format!("{entry}: `FilletCornerKind` has no variant {head}"));
        } else if tail != "-" && !known(&declines, tail) {
            problems.push(format!("{entry}: `SetbackDecline` has no variant {tail}"));
        }
    }
    if problems.is_empty() {
        if lines.is_empty() && declines.is_none() {
            return Ok("legacy-corners: not seeded yet (it waits for BT-61's class and BT-16's census)".to_owned());
        }
        Ok(format!("legacy-corners: {} corners still built by an old corner or not built", lines.len()))
    } else {
        Err(format!("{} problem(s):\n  {}", problems.len(), problems.join("\n  ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consumer_sites(source: &str, plan_file: bool) -> Sites {
        scan_file(&syn::parse_file(source).unwrap(), Gate::Consumers { plan_file })
    }

    fn layer_sites(source: &str) -> Sites {
        scan_file(&syn::parse_file(source).unwrap(), Gate::Layer)
    }

    fn patterns(sites: &Sites, site: &str) -> Vec<String> {
        sites[site].iter().cloned().collect()
    }

    #[test]
    fn consumers_are_found_per_function_outside_tests() {
        let s = consumer_sites(
            r#"
            fn reads(p: &Piece, s: &Session) -> usize { s.rolled_faces.len() + p.rolled_edges() + s.rollover_proof.len() }
            fn names(g: FilletGeomType, e: FilletEdgeType) -> bool {
                matches!(g, FilletGeomType::TangentRollover) && e == FilletEdgeType::OnExtendEdge
            }
            fn builds(rolled_faces: Vec<u8>) -> S { S { rolled_edges: vec![], rolled_faces } }
            impl Q { fn arm(g: FilletGeomType) { match g { FilletGeomType::CliffRollover => {}, _ => {} } } }
            fn other(g: FilletGeomType) -> bool { g == FilletGeomType::Plain && s.solver.is_some() }
            #[cfg(test)] mod tests { fn fixture(s: &S) { s.rolled_faces.len(); } }
            "#,
            false,
        );
        let keys: Vec<&str> = s.keys().map(String::as_str).collect();
        assert_eq!(keys, ["Q::arm", "builds", "names", "reads"]);
        assert_eq!(patterns(&s, "reads"), ["rolled_edges", "rolled_faces", "rollover_proof"]);
        assert_eq!(patterns(&s, "names"), ["FilletEdgeType::OnExtendEdge", "FilletGeomType::TangentRollover"]);
        assert_eq!(patterns(&s, "builds"), ["rolled_edges", "rolled_faces"]);
        assert_eq!(patterns(&s, "Q::arm"), ["FilletGeomType::CliffRollover"]);
    }

    #[test]
    fn solver_and_geom_count_only_in_a_file_that_works_on_the_plan() {
        let source = "fn f(p: &Piece) -> bool { p.solver.is_some() && p.geom.is_none() }";
        assert!(consumer_sites(source, false).is_empty());
        assert_eq!(patterns(&consumer_sites(source, true), "f"), [".geom", ".solver"]);
    }

    #[test]
    fn the_layer_gate_finds_the_drivers_the_roll_over_and_the_fit_search() {
        let s = layer_sites(
            r#"
            fn drive(b: &Body) { let x = crossing_in_turns(b); set_roll_over_pass(1); k.roll_over(2); }
            fn fit() { with_largest_fit(w, "radius", || largest_that_fits(1.0, None, blend)); }
            fn stopped(s: &Stopped) -> bool { s.roll_overs.is_empty() }
            fn plain(s: &Stopped) -> bool { s.roll_over == 1 }
            #[test] fn t() { crossing_in_turns(b); }
            "#,
        );
        let keys: Vec<&str> = s.keys().map(String::as_str).collect();
        assert_eq!(keys, ["drive", "fit", "stopped"]);
        assert_eq!(patterns(&s, "drive"), ["crossing_in_turns()", "roll_over()", "set_roll_over_pass()"]);
        assert_eq!(patterns(&s, "fit"), ["largest_that_fits()", "with_largest_fit()"]);
        assert_eq!(patterns(&s, "stopped"), [".roll_overs"]);
    }

    #[test]
    fn a_retry_builds_again_after_an_err() {
        let s = layer_sites(
            r#"
            fn in_an_err_arm(b: &Body) -> R { match go(b) { Ok(x) => x, Err(_) => fillet(b, 0.5) } }
            fn in_an_if_let(b: &Body) { if let Err(e) = go(b) { chamfer(b, e) } }
            fn after_is_err(b: &Body) { let r = go(b); if r.is_err() { concave_overflow_round(b) } }
            fn in_or_else(b: &Body) -> R { go(b).or_else(|_| boolean(b, b)) }
            fn sequential(b: &Body) { let first = pass_on(b); if first.is_ok() { return first } pass_on(b) }
            fn guarded(b: &Body) { let first = pass_on(b); let again = matches!(&first, Err(Refused::Error(e)) if seam(e)).then(|| pass_turning_seams(b)); }
            fn one_build_after_a_test(b: &Body) { match go(b) { Err(e) => log(e), Ok(_) => {} } fillet(b, 1.0); }
            fn two_builds_no_test(b: &Body) { fillet(b, 1.0); fillet(b, 2.0); }
            fn an_err_before_the_build(b: &Body) { if let Err(e) = go(b) { log(e) } else { fillet(b, 1.0) } }
            "#,
        );
        let keys: Vec<&str> = s.keys().map(String::as_str).collect();
        assert_eq!(keys, ["after_is_err", "guarded", "in_an_err_arm", "in_an_if_let", "in_or_else", "sequential"]);
        assert!(s.values().all(|p| p.len() == 1 && p.contains("retry")));
    }

    #[test]
    fn matches_with_a_guard_is_read() {
        let (e, pat, guard) = syn::parse::Parser::parse_str(matches_args, "&first, Err(Refused::Error(e)) | Err(_) if seam(e),").unwrap();
        assert!(matches!(e, syn::Expr::Reference(_)) && matches!(pat, syn::Pat::Or(_)) && guard.is_some());
    }

    const LISTED: &str = "# note\na.rs:f rolled_edges, rolled_faces\nb.rs:g .roll_overs\n";

    fn sites(items: &[(&str, &[&str])]) -> Sites {
        items.iter().map(|(s, p)| (s.to_string(), p.iter().map(|p| p.to_string()).collect())).collect()
    }

    #[test]
    fn listed_sites_pass_and_give_the_counts() {
        let ok = grade("consumers", LISTED, &sites(&[("a.rs:f", &["rolled_edges", "rolled_faces"]), ("b.rs:g", &[".roll_overs"])]), "r").unwrap();
        assert!(ok.contains("2 listed sites, 3 patterns"), "{ok}");
    }

    #[test]
    fn a_new_site_or_pattern_fails() {
        let both = sites(&[("a.rs:f", &["rolled_edges", "rolled_faces"]), ("b.rs:g", &[".roll_overs"])]);
        let mut with_site = both.clone();
        with_site.insert("c.rs:h".into(), ["rolled_faces".to_string()].into());
        assert!(grade("consumers", LISTED, &with_site, "r").unwrap_err().contains("NEW: c.rs:h"));
        let mut with_pattern = both;
        with_pattern.get_mut("b.rs:g").unwrap().insert("roll_over()".into());
        assert!(grade("consumers", LISTED, &with_pattern, "r").unwrap_err().contains("NEW: b.rs:g gains roll_over()"));
    }

    #[test]
    fn a_listed_site_that_is_gone_fails() {
        let e = grade("consumers", LISTED, &sites(&[("a.rs:f", &["rolled_edges", "rolled_faces"])]), "r").unwrap_err();
        assert!(e.contains("FIXED: b.rs:g is gone"), "{e}");
        let e = grade("consumers", LISTED, &sites(&[("a.rs:f", &["rolled_faces"]), ("b.rs:g", &[".roll_overs"])]), "r").unwrap_err();
        assert!(e.contains("FIXED: a.rs:f no longer has rolled_edges"), "{e}");
    }

    #[test]
    fn the_list_is_sorted_with_a_pattern_each() {
        assert!(grade("c", "b.rs:g x\na.rs:f x\n", &sites(&[]), "r").is_err());
        assert!(grade("c", "a.rs:f\n", &sites(&[("a.rs:f", &["x"])]), "r").is_err());
    }

    #[test]
    fn producers_are_not_consumers() {
        let p = |r: &str| is_producer(&format!("{PLAN_DIR}/{r}"));
        assert!(p("build.rs") && p("produce.rs") && p("produce/crease.rs"));
        assert!(!p("read.rs") && !p("canonical.rs"));
        assert!(!is_producer("solidcore/crates/solidcore-blend/src/blend/produce/x.rs"));
    }

    #[test]
    fn the_corner_list_names_real_variants() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("solidcraft-blend-plan-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(root.join(CORNER_KINDS).parent().unwrap()).unwrap();
        std::fs::write(root.join(CORNER_KINDS), "pub enum FilletCornerKind { NByOne, Open }").unwrap();
        assert!(legacy(&root, "Open/Anything why\nUnbuilt/Anything why\nNByOne/- why\n").is_err(), "unsorted");
        assert!(legacy(&root, "NByOne/- why\nOpen/Anything why\nUnbuilt/Anything why\n").is_ok(), "names are free until the class exists");
        assert!(legacy(&root, "Missing/- why\n").unwrap_err().contains("no variant Missing"));
        assert!(legacy(&root, "NByOne why\n").unwrap_err().contains("write `<FilletCornerKind>"));
        std::fs::create_dir_all(root.join(CORNER_CLASS).parent().unwrap()).unwrap();
        std::fs::write(root.join(CORNER_CLASS), "pub enum SetbackDecline { EqualRounds } pub enum Unbuilt { PartlyBlended }").unwrap();
        assert!(legacy(&root, "NByOne/EqualRounds why\nUnbuilt/PartlyBlended why\n").is_ok());
        assert!(legacy(&root, "NByOne/Other why\n").unwrap_err().contains("no variant Other"));
        assert!(legacy(&root, "Unbuilt/Other why\n").unwrap_err().contains("no variant Other"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_workspace_has_no_new_blend_plan_sites() {
        run(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(), &[]).unwrap();
    }
}
