//! Differential tests: the processor against a literal implementation of
//! the three-step model of ECMA-376 Part 3 §9 (mark ignored/unwrapped,
//! mark selected branches, construct the output), on generated documents.
//!
//! §9.1: "MCE processors are conformant as long as output documents created
//! and mismatches signaled … are consistent with those created and signaled
//! by these steps."

use std::collections::{HashMap, HashSet};

use super::*;

const BASE: &str = "urn:b";
const NS: [&str; 4] = [BASE, "urn:n1", "urn:n2", "urn:n3"];

/// xorshift64*: small, deterministic, good enough for test generation.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

// ---------------------------------------------------------------------------
// Generator of conformant documents

struct Gen {
    rng: Rng,
    /// In-scope prefixes: (prefix, namespace index).
    scope: Vec<(String, usize)>,
    counter: usize,
}

impl Gen {
    fn prefix_for(&mut self, ns: usize) -> String {
        let candidates: Vec<String> = self
            .scope
            .iter()
            .rev()
            .filter(|(p, n)| {
                *n == ns && self.scope.iter().rev().find(|(q, _)| q == p).map(|(_, m)| *m) == Some(ns)
            })
            .map(|(p, _)| p.clone())
            .collect();
        candidates[self.rng.below(candidates.len())].clone()
    }

    fn random_prefix(&mut self) -> String {
        let ns = 1 + self.rng.below(3);
        self.prefix_for(ns)
    }

    fn maybe_declare(&mut self, out: &mut String) -> usize {
        let mut added = 0;
        if self.rng.chance(20) {
            self.counter += 1;
            let ns = 1 + self.rng.below(3);
            let p = format!("l{}", self.counter);
            out.push_str(&format!(r#" xmlns:{p}="{}""#, NS[ns]));
            self.scope.push((p, ns));
            added += 1;
        }
        // Occasionally rebind an existing prefix to another namespace.
        if self.rng.chance(5) {
            let ns = 1 + self.rng.below(3);
            let p = format!("p{}", 1 + self.rng.below(3));
            out.push_str(&format!(r#" xmlns:{p}="{}""#, NS[ns]));
            self.scope.push((p, ns));
            added += 1;
        }
        added
    }

    fn element(&mut self, depth: usize, ignorable: &[usize], out: &mut String) {
        if depth > 0 && self.rng.chance(25) {
            self.alternate_content(depth, ignorable, out);
            return;
        }
        let mark = self.scope.len();
        let mut head = String::new();
        self.maybe_declare(&mut head);
        let ns = if self.rng.chance(50) {
            0
        } else {
            1 + self.rng.below(3)
        };
        let local = format!("e{}", self.rng.below(3));
        let name = if ns == 0 {
            local
        } else {
            format!("{}:{local}", self.prefix_for(ns))
        };
        let mut ign = ignorable.to_vec();
        if self.rng.chance(30) {
            let mut tokens = Vec::new();
            for _ in 0..1 + self.rng.below(2) {
                let n = 1 + self.rng.below(3);
                tokens.push(self.prefix_for(n));
                ign.push(n);
            }
            head.push_str(&format!(r#" mc:Ignorable="{}""#, tokens.join(" ")));
        }
        if !ign.is_empty() && self.rng.chance(30) {
            let n = ign[self.rng.below(ign.len())];
            let p = self.prefix_for(n);
            let local = if self.rng.chance(40) {
                "*".to_owned()
            } else {
                format!("e{}", self.rng.below(3))
            };
            head.push_str(&format!(r#" mc:ProcessContent="{p}:{local}""#));
        }
        if self.rng.chance(8) {
            let p = self.random_prefix();
            head.push_str(&format!(r#" mc:MustUnderstand="{p}""#));
        }
        if self.rng.chance(40) {
            head.push_str(r#" a="1""#);
        }
        if self.rng.chance(35) {
            let p = self.random_prefix();
            head.push_str(&format!(r#" {p}:at="v""#));
        }
        out.push_str(&format!("<{name}{head}>"));
        if depth < 4 {
            for _ in 0..self.rng.below(4) {
                if self.rng.chance(20) {
                    out.push('t');
                } else {
                    self.element(depth + 1, &ign, out);
                }
            }
        }
        out.push_str(&format!("</{name}>"));
        self.scope.truncate(mark);
    }

    fn alternate_content(&mut self, depth: usize, ignorable: &[usize], out: &mut String) {
        let mark = self.scope.len();
        let mut head = String::new();
        self.maybe_declare(&mut head);
        let mut ign = ignorable.to_vec();
        if self.rng.chance(20) {
            let n = 1 + self.rng.below(3);
            head.push_str(&format!(r#" mc:Ignorable="{}""#, self.prefix_for(n)));
            ign.push(n);
        }
        if self.rng.chance(8) {
            let p = self.random_prefix();
            head.push_str(&format!(r#" mc:MustUnderstand="{p}""#));
        }
        out.push_str(&format!("<mc:AlternateContent{head}>"));
        for _ in 0..1 + self.rng.below(3) {
            let cmark = self.scope.len();
            let mut chead = String::new();
            self.maybe_declare(&mut chead);
            let mut reqs = Vec::new();
            for _ in 0..1 + self.rng.below(2) {
                reqs.push(self.random_prefix());
            }
            let mut branch_ign = ign.clone();
            if self.rng.chance(10) {
                let n = 1 + self.rng.below(3);
                chead.push_str(&format!(r#" mc:Ignorable="{}""#, self.prefix_for(n)));
                branch_ign.push(n);
            }
            out.push_str(&format!(r#"<mc:Choice Requires="{}"{chead}>"#, reqs.join(" ")));
            for _ in 0..self.rng.below(3) {
                self.element(depth + 1, &branch_ign, out);
            }
            out.push_str("</mc:Choice>");
            self.scope.truncate(cmark);
        }
        if self.rng.chance(70) {
            out.push_str("<mc:Fallback>");
            for _ in 0..self.rng.below(3) {
                self.element(depth + 1, &ign, out);
            }
            out.push_str("</mc:Fallback>");
        }
        out.push_str("</mc:AlternateContent>");
        self.scope.truncate(mark);
    }
}

fn generate(seed: u64) -> (String, Config) {
    let mut g = Gen {
        rng: Rng(seed.max(1)),
        scope: vec![
            ("p1".into(), 1),
            ("p2".into(), 2),
            ("p3".into(), 3),
            ("q1".into(), 1),
            // Never rebound, so every namespace always has a prefix.
            ("r1".into(), 1),
            ("r2".into(), 2),
            ("r3".into(), 3),
        ],
        counter: 0,
    };
    let mut body = String::new();
    for _ in 0..1 + g.rng.below(4) {
        g.element(1, &[], &mut body);
    }
    let xml = format!(
        r#"<r xmlns="{BASE}" xmlns:mc="{MCNS}" xmlns:p1="{n1}" xmlns:p2="{n2}" xmlns:p3="{n3}" xmlns:q1="{n1}" xmlns:r1="{n1}" xmlns:r2="{n2}" xmlns:r3="{n3}">{body}</r>"#,
        n1 = NS[1],
        n2 = NS[2],
        n3 = NS[3]
    );
    let mut config = Config::new().understand(BASE);
    for uri in &NS[1..] {
        if g.rng.chance(50) {
            config = config.understand(uri);
        }
    }
    if g.rng.chance(30) {
        config = config.extension_element(NS[1], "e2");
    }
    (xml, config)
}

// ---------------------------------------------------------------------------
// Reference model

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark {
    Ignored,
    Unwrapped,
}

type Path = Vec<usize>;

struct Model<'c> {
    cfg: &'c Config,
    marks: HashMap<Path, Mark>,
    ignored_attrs: HashSet<(Path, usize)>,
    selected: HashSet<Path>,
    mismatches: Vec<String>,
}

fn declarations(e: &RawElement) -> Vec<(String, String)> {
    e.attributes
        .iter()
        .filter(|a| a.is_namespace_declaration() && !a.name.local.is_empty())
        .map(|a| (a.name.local.to_string(), a.value.clone()))
        .collect()
}

fn resolve(scope: &[(String, String)], prefix: &str) -> Option<String> {
    scope
        .iter()
        .rev()
        .find(|(p, _)| p == prefix)
        .map(|(_, u)| u.clone())
}

fn is_mc(e: &RawElement, local: &str) -> bool {
    e.name.is(Ns::MC, local)
}

impl Model<'_> {
    fn understood(&self, uri: &str) -> bool {
        self.cfg.understands(uri)
    }

    /// Step 1 (§9.2).
    fn step1(
        &mut self,
        e: &RawElement,
        path: &mut Path,
        scope: &mut Vec<(String, String)>,
        ignorable: &[String],
        pcs: &[(String, Option<String>)],
    ) {
        if self.cfg.is_extension(&e.name) {
            return;
        }
        let mark = scope.len();
        scope.extend(declarations(e));
        let mut ign = ignorable.to_vec();
        if let Some(v) = e.attr(Ns::MC, "Ignorable") {
            ign.extend(v.split_whitespace().filter_map(|p| resolve(scope, p)));
        }
        let mut pc = pcs.to_vec();
        if let Some(v) = e.attr(Ns::MC, "ProcessContent") {
            for t in v.split_whitespace() {
                let (p, l) = t.split_once(':').unwrap();
                if let Some(u) = resolve(scope, p) {
                    pc.push((u, (l != "*").then(|| l.to_owned())));
                }
            }
        }
        let uri = e.name.uri().to_owned();
        if e.name.ns != Ns::MC && ign.contains(&uri) && !self.understood(&uri) {
            let matches = pc
                .iter()
                .any(|(u, l)| *u == uri && l.as_deref().is_none_or(|l| l == &*e.name.local));
            self.marks.insert(
                path.clone(),
                if matches { Mark::Unwrapped } else { Mark::Ignored },
            );
        }
        for (i, a) in e.attributes.iter().enumerate() {
            if a.is_namespace_declaration() || a.name.ns == Ns::MC {
                continue;
            }
            let u = a.name.uri();
            if !u.is_empty() && ign.iter().any(|x| x == u) && !self.understood(u) {
                self.ignored_attrs.insert((path.clone(), i));
            }
        }
        for (ci, c) in e.elements().enumerate() {
            path.push(ci);
            self.step1(c, path, scope, &ign, &pc);
            path.pop();
        }
        scope.truncate(mark);
    }

    /// Step 2 (§9.3).
    fn step2(&mut self, e: &RawElement, path: &mut Path, scope: &mut Vec<(String, String)>) {
        if self.cfg.is_extension(&e.name) {
            return;
        }
        let mark = scope.len();
        scope.extend(declarations(e));
        if is_mc(e, "AlternateContent") {
            let mut any = false;
            for (ci, c) in e.elements().enumerate() {
                if is_mc(c, "Choice") {
                    let cmark = scope.len();
                    scope.extend(declarations(c));
                    let ok = c.attr(Ns::NONE, "Requires").is_some_and(|r| {
                        r.split_whitespace()
                            .all(|p| resolve(scope, p).is_some_and(|u| self.understood(&u)))
                    });
                    scope.truncate(cmark);
                    if ok && !any {
                        let mut p = path.clone();
                        p.push(ci);
                        self.selected.insert(p);
                        any = true;
                    }
                } else if is_mc(c, "Fallback") && !any {
                    let mut p = path.clone();
                    p.push(ci);
                    self.selected.insert(p);
                    any = true;
                }
            }
        }
        for (ci, c) in e.elements().enumerate() {
            path.push(ci);
            self.step2(c, path, scope);
            path.pop();
        }
        scope.truncate(mark);
    }

    fn must_understand(&mut self, e: &RawElement, scope: &[(String, String)], names: &[String]) {
        if let Some(v) = e.attr(Ns::MC, "MustUnderstand") {
            for p in v.split_whitespace() {
                if !resolve(scope, p).is_some_and(|u| self.understood(&u)) {
                    self.mismatches.push(names.join("/"));
                }
            }
        }
    }

    fn content(
        &mut self,
        e: &RawElement,
        path: &mut Path,
        scope: &mut Vec<(String, String)>,
        names: &mut Vec<String>,
    ) -> Vec<RawNode> {
        let mut out = Vec::new();
        let mut ci = 0;
        for n in &e.children {
            match n {
                RawNode::Text(t) => out.push(RawNode::Text(t.clone())),
                RawNode::Element(c) => {
                    path.push(ci);
                    out.extend(self.step3(c, path, scope, names));
                    path.pop();
                    ci += 1;
                }
            }
        }
        out
    }

    /// Step 3 (§9.4).
    fn step3(
        &mut self,
        e: &RawElement,
        path: &mut Path,
        scope: &mut Vec<(String, String)>,
        names: &mut Vec<String>,
    ) -> Vec<RawNode> {
        if self.cfg.is_extension(&e.name) {
            return vec![RawNode::Element(e.clone())];
        }
        let mark = scope.len();
        scope.extend(declarations(e));
        names.push(display_name(&e.name));
        let out = match self.marks.get(path.as_slice()).copied() {
            Some(Mark::Ignored) => Vec::new(),
            Some(Mark::Unwrapped) => {
                self.must_understand(e, scope, names);
                self.content(e, path, scope, names)
            }
            None if is_mc(e, "AlternateContent") => {
                let mut sel = None;
                for (ci, c) in e.elements().enumerate() {
                    let mut p = path.clone();
                    p.push(ci);
                    if !is_mc(c, "Choice")
                        && !is_mc(c, "Fallback")
                        && self.marks.get(&p) != Some(&Mark::Ignored)
                    {
                        self.mismatches.push(names.join("/"));
                    }
                    if self.selected.contains(&p) && sel.is_none() {
                        sel = Some((ci, c));
                    }
                }
                self.must_understand(e, scope, names);
                match sel {
                    None => Vec::new(),
                    Some((ci, s)) => {
                        let smark = scope.len();
                        scope.extend(declarations(s));
                        names.push(display_name(&s.name));
                        self.must_understand(s, scope, names);
                        path.push(ci);
                        let nodes = self.content(s, path, scope, names);
                        path.pop();
                        names.pop();
                        scope.truncate(smark);
                        nodes
                    }
                }
            }
            None => {
                self.must_understand(e, scope, names);
                if e.name.ns != Ns::MC && !self.understood(e.name.uri()) {
                    self.mismatches.push(names.join("/"));
                }
                let mut attributes = Vec::new();
                for (i, a) in e.attributes.iter().enumerate() {
                    if a.is_namespace_declaration() {
                        attributes.push(a.clone());
                    } else if a.name.ns == Ns::MC || self.ignored_attrs.contains(&(path.clone(), i)) {
                    } else {
                        if !self.understood(a.name.uri()) {
                            self.mismatches.push(names.join("/"));
                        }
                        attributes.push(a.clone());
                    }
                }
                let children = self.content(e, path, scope, names);
                vec![RawNode::Element(RawElement {
                    name: e.name.clone(),
                    attributes,
                    children,
                })]
            }
        };
        names.pop();
        scope.truncate(mark);
        out
    }
}

fn reference(root: &RawElement, cfg: &Config) -> (Vec<RawNode>, Vec<String>) {
    let mut m = Model {
        cfg,
        marks: HashMap::new(),
        ignored_attrs: HashSet::new(),
        selected: HashSet::new(),
        mismatches: Vec::new(),
    };
    m.step1(root, &mut Vec::new(), &mut Vec::new(), &[], &[]);
    m.step2(root, &mut Vec::new(), &mut Vec::new());
    let mut names = vec![String::new()];
    let nodes = m.step3(root, &mut Vec::new(), &mut Vec::new(), &mut names);
    (nodes, m.mismatches)
}

fn element_of(nodes: &[RawNode]) -> &RawElement {
    match nodes {
        [RawNode::Element(e)] => e,
        other => panic!("one root element expected, got {other:?}"),
    }
}

fn no_mc_outside_extensions(e: &RawElement, cfg: &Config) -> bool {
    if cfg.is_extension(&e.name) {
        return true;
    }
    e.name.ns != Ns::MC
        && e.attributes.iter().all(|a| a.name.ns != Ns::MC)
        && e.elements().all(|c| no_mc_outside_extensions(c, cfg))
}

fn all_understood_outside_extensions(e: &RawElement, cfg: &Config) -> bool {
    if cfg.is_extension(&e.name) {
        return true;
    }
    cfg.understands(e.name.uri())
        && e.attributes
            .iter()
            .all(|a| a.is_namespace_declaration() || cfg.understands(a.name.uri()))
        && e.elements().all(|c| all_understood_outside_extensions(c, cfg))
}

#[test]
fn processor_agrees_with_the_three_step_model() {
    let cases = std::env::var("OPENXML_MCE_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000u64);
    let mut with_alternate_content = 0;
    let mut with_mismatch = 0;
    for seed in 1..=cases {
        let (xml, cfg) = generate(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let input = RawElement::parse(&xml)
            .unwrap_or_else(|e| panic!("seed {seed}: generator wrote bad XML: {e}\n{xml}"));
        let ours = process(&input, &cfg);
        let nonconf: Vec<_> = ours
            .issues
            .iter()
            .filter(|i| i.kind == IssueKind::Nonconformance)
            .collect();
        assert!(
            nonconf.is_empty(),
            "seed {seed}: generator wrote a non-conformant document: {nonconf:?}\n{xml}"
        );

        let (expected_nodes, mut expected_mismatches) = reference(&input, &cfg);
        let ours_root = element_of(&ours.nodes);
        let expected_root = element_of(&expected_nodes);
        let diff = semantic_diff(expected_root, ours_root);
        assert!(
            diff.is_empty(),
            "seed {seed}: outputs differ {diff:#?}\ninput: {xml}\nours: {}",
            ours_root.to_xml()
        );

        let mut our_mismatches: Vec<String> = ours
            .issues
            .iter()
            .filter(|i| i.kind == IssueKind::Mismatch)
            .map(|i| i.path.clone())
            .collect();
        our_mismatches.sort();
        expected_mismatches.sort();
        assert_eq!(
            our_mismatches, expected_mismatches,
            "seed {seed}: mismatches differ\n{xml}"
        );

        // Invariants of the output.
        assert!(
            no_mc_outside_extensions(ours_root, &cfg),
            "seed {seed}: MC markup left\n{xml}"
        );
        if our_mismatches.is_empty() {
            assert!(
                all_understood_outside_extensions(ours_root, &cfg),
                "seed {seed}: not-understood markup left without a mismatch\n{xml}"
            );
            // Idempotent: processing the output again changes nothing.
            let again = process(ours_root, &cfg);
            assert!(again.issues.is_empty(), "seed {seed}: {:?}", again.issues);
            assert!(
                semantic_diff(ours_root, element_of(&again.nodes)).is_empty(),
                "seed {seed}: not idempotent"
            );
        } else {
            with_mismatch += 1;
        }
        // The output re-parses to the same tree.
        let reparsed = RawElement::parse(&ours_root.to_xml()).unwrap();
        assert!(
            semantic_diff(ours_root, &reparsed).is_empty(),
            "seed {seed}: output does not re-parse"
        );
        if xml.contains("mc:AlternateContent") {
            with_alternate_content += 1;
        }
    }
    // The generator exercises the interesting paths.
    assert!(with_alternate_content > cases / 4, "{with_alternate_content}");
    assert!(
        with_mismatch > cases / 20 && with_mismatch < cases * 3 / 4,
        "{with_mismatch}"
    );
}

#[test]
fn understanding_everything_keeps_all_but_the_first_choices() {
    for seed in 1..=500u64 {
        let (xml, _) = generate(seed * 7919);
        let input = RawElement::parse(&xml).unwrap();
        let cfg = Config::new()
            .understand(NS[0])
            .understand(NS[1])
            .understand(NS[2])
            .understand(NS[3]);
        let out = process(&input, &cfg);
        assert!(out.issues.is_empty(), "seed {seed}: {:?}", out.issues);
        // Nothing is ignorable-and-not-understood, so only AlternateContent
        // changes the element count: count the elements of first Choices.
        fn expected_count(e: &RawElement) -> usize {
            if is_mc(e, "AlternateContent") {
                return e
                    .elements()
                    .next()
                    .map_or(0, |c| c.elements().map(expected_count).sum());
            }
            1 + e.elements().map(expected_count).sum::<usize>()
        }
        fn count(e: &RawElement) -> usize {
            1 + e.elements().map(count).sum::<usize>()
        }
        assert_eq!(
            count(element_of(&out.nodes)),
            expected_count(&input),
            "seed {seed}\n{xml}"
        );
    }
}

#[test]
fn processing_never_panics_on_mutated_input() {
    // Random byte-level mutations of generated documents: whatever parses
    // must process without panicking and write well-formed XML.
    let mut rng = Rng(0xDEAD_BEEF);
    let mut processed = 0;
    for seed in 1..=600u64 {
        let (xml, cfg) = generate(seed * 104_729);
        let mut bytes = xml.into_bytes();
        for _ in 0..1 + rng.below(4) {
            let i = rng.below(bytes.len());
            match rng.below(3) {
                0 => bytes[i] = b"<>/:= \"amcCR"[rng.below(12)],
                1 => {
                    bytes.remove(i);
                }
                _ => bytes.insert(i, b"<>/:=\" x"[rng.below(8)]),
            }
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Ok(input) = RawElement::parse(&text) else {
            continue;
        };
        let out = process(&input, &cfg);
        for n in &out.nodes {
            if let RawNode::Element(e) = n {
                RawElement::parse(&e.to_xml()).expect("output is well-formed");
            }
        }
        processed += 1;
    }
    assert!(processed > 50, "{processed}");
}
