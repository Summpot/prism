//! Guard explicit cross-domain references. The tunnel endpoints depend on control,
//! which consumes manager and transport, so the tunnel submodules are separate nodes.
//! This is a syntax check, without name resolution or macro expansion.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use syn::visit::{self, Visit};
use syn::{Attribute, ItemMod, ItemUse, UseTree};

type Edges = BTreeMap<String, BTreeSet<String>>;

fn owner(parts: &[String]) -> Option<String> {
    match parts {
        [root, ..] if root == "ffi" => Some(root.clone()),
        [root, name, sub, ..] if root == "prism" && name == "tunnel" => {
            Some(format!("{name}::{sub}"))
        }
        [root, name, ..] if root == "prism" && name != "tunnel" => Some(name.clone()),
        _ => None,
    }
}

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Ident>()
                .is_ok_and(|name| name == "test")
    })
}

#[derive(Default)]
struct Imports {
    module: Vec<String>,
    edges: Edges,
}

impl Imports {
    fn record(&mut self, parts: &[String]) {
        let Some(from) = owner(&self.module) else {
            return;
        };
        // A relative path inside the same owner adds no edge. The app, admin
        // and proxy modules also import the tunnel namespace as a whole.
        let target = match parts.first().map(String::as_str) {
            Some("crate") => parts[1..].to_vec(),
            Some("super") => {
                let up = parts.iter().take_while(|name| *name == "super").count();
                let mut target = self.module[..self.module.len() - up].to_vec();
                target.extend_from_slice(&parts[up..]);
                target
            }
            Some("tunnel") if parts.len() > 2 => {
                let mut target = vec!["prism".into()];
                target.extend_from_slice(parts);
                target
            }
            _ => return,
        };
        if let Some(to) = owner(&target)
            && from != to
        {
            self.edges.entry(from).or_default().insert(to);
        }
    }

    fn import(&mut self, mut path: Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Group(group) => {
                for item in &group.items {
                    self.import(path.clone(), item);
                }
                return;
            }
            UseTree::Path(item) => {
                path.push(item.ident.to_string());
                return self.import(path, &item.tree);
            }
            UseTree::Name(item) => path.push(item.ident.to_string()),
            UseTree::Rename(item) => path.push(item.ident.to_string()),
            UseTree::Glob(_) => {}
        }
        self.record(&path);
    }
}

impl<'a> Visit<'a> for Imports {
    fn visit_item_mod(&mut self, item: &'a ItemMod) {
        if test_only(&item.attrs) {
            return;
        }
        self.module.push(item.ident.to_string());
        if let Some((_, items)) = &item.content {
            for child in items {
                self.visit_item(child);
            }
        } else {
            let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
            let path = base.join(self.module.iter().collect::<PathBuf>());
            let file = if path.with_extension("rs").is_file() {
                path.with_extension("rs")
            } else {
                path.join("mod.rs")
            };
            let source = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            self.visit_file(&syn::parse_file(&source).unwrap());
        }
        self.module.pop();
    }

    fn visit_item_use(&mut self, item: &'a ItemUse) {
        if !test_only(&item.attrs) {
            self.import(Vec::new(), &item.tree);
        }
    }

    fn visit_item_fn(&mut self, item: &'a syn::ItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_item_fn(self, item);
        }
    }

    fn visit_path(&mut self, path: &'a syn::Path) {
        self.record(
            &path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>(),
        );
        visit::visit_path(self, path);
    }
}

fn check<'a>(
    from: &'a str,
    edges: &'a Edges,
    path: &mut Vec<&'a str>,
    seen: &mut BTreeSet<&'a str>,
) {
    if let Some(start) = path.iter().position(|name| *name == from) {
        panic!(
            "circular module references: {} -> {from}",
            path[start..].join(" -> ")
        );
    }
    if !seen.insert(from) {
        return;
    }
    path.push(from);
    if let Some(targets) = edges.get(from) {
        for target in targets {
            check(target, edges, path, seen);
        }
    }
    path.pop();
}

#[test]
fn explicit_module_dependencies_stay_acyclic() {
    let root = include_str!("../../src/lib.rs");
    let mut imports = Imports::default();
    imports.visit_file(&syn::parse_file(root).unwrap());
    let edges = imports.edges;
    assert!(!edges.is_empty());
    let mut seen = BTreeSet::new();
    for owner in edges.keys() {
        check(owner, &edges, &mut Vec::new(), &mut seen);
    }
}
