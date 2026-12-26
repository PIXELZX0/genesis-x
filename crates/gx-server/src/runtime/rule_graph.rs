//! The graph of a model rule, as the panel's editor draws it. A request comes in at the
//! start node and follows the wires: from a model along `fail` when it fails and along
//! `limit` when its provider has no room, out of a split along one of its branches, and out
//! of a router along the route a System One model picks for it (see [`super::route`]).
//! [`super::models`] walks it.
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use uuid::Uuid;

const MAX_NODES: usize = 40;
const MAX_BRANCHES: usize = 10;
const MAX_WEIGHT: u32 = 100;
/// Longest texts of a router. All of them and what it reads of a conversation have to fit
/// in the 64 KiB an Ollama server takes.
const MAX_ROUTE_NAME: usize = 60;
const MAX_ROUTE_DESCRIPTION: usize = 500;
const MAX_INSTRUCTIONS: usize = 2_000;

/// What becomes of a conversation whose branch of a split, or route of a router, is at its
/// provider's limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnLimit {
    /// Another branch with room takes it for now.
    #[default]
    Next,
    /// It waits for its own.
    Wait,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub kind: Kind,
    /// Where the editor draws it.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// Where requests come in; its wire leaves from `out`.
    Start,
    /// Wires leave from `fail` and `limit`.
    Model { credential_id: Uuid, model: String },
    /// Each conversation gets one branch, as often as its weight says, and keeps it. The
    /// wire of a branch leaves from its index in `weights`.
    Split {
        weights: Vec<u32>,
        #[serde(default)]
        on_limit: OnLimit,
    },
    /// A System One model reads what each run is asked and picks a route. The wire of a
    /// route leaves from its index in `routes`; the one from `else` is taken when no route
    /// is likely enough or the model did not decide.
    Router {
        credential_id: Uuid,
        model: String,
        /// The question it answers; empty asks which route fits best.
        #[serde(default)]
        instructions: String,
        routes: Vec<Route>,
        /// How likely the likeliest route has to be, 0 to 1.
        #[serde(default)]
        min_probability: f64,
        #[serde(default)]
        on_limit: OnLimit,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub name: String,
    /// Which requests go this way, for the model that picks.
    #[serde(default)]
    pub description: String,
}

impl Kind {
    /// The outputs wires can leave from.
    fn ports(&self) -> Vec<String> {
        let numbered = |n: usize| (0..n).map(|i| i.to_string());
        match self {
            Self::Start => vec!["out".into()],
            Self::Model { .. } => vec!["fail".into(), "limit".into()],
            Self::Split { weights, .. } => numbered(weights.len()).collect(),
            Self::Router { routes, .. } => numbered(routes.len()).chain(["else".into()]).collect(),
        }
    }

    /// Tidy what the node does and refuse what cannot run.
    pub fn check(&mut self) -> Result<(), String> {
        let check_model = |model: &mut String, node: &str| {
            *model = model.trim().to_string();
            if model.is_empty() || model.len() > 200 {
                return Err(format!("every {node} node needs a model"));
            }
            Ok(())
        };
        match self {
            Self::Start => {}
            Self::Model { model, .. } => check_model(model, "model")?,
            Self::Split { weights, .. } => {
                if weights.is_empty() || weights.len() > MAX_BRANCHES {
                    return Err(format!("a split has 1 to {MAX_BRANCHES} branches"));
                }
                if weights.iter().any(|w| !(1..=MAX_WEIGHT).contains(w)) {
                    return Err(format!("weights must be between 1 and {MAX_WEIGHT}"));
                }
            }
            Self::Router { model, instructions, routes, min_probability, .. } => {
                check_model(model, "router")?;
                *instructions = instructions.trim().to_string();
                if instructions.chars().count() > MAX_INSTRUCTIONS {
                    return Err(format!("the question of a router has at most {MAX_INSTRUCTIONS} characters"));
                }
                if !(2..=MAX_BRANCHES).contains(&routes.len()) {
                    return Err(format!("a router has 2 to {MAX_BRANCHES} routes"));
                }
                if !(0.0..=1.0).contains(min_probability) {
                    return Err("the least probability of a router is between 0 and 1".into());
                }
                let mut names = HashSet::new();
                for r in routes {
                    r.name = r.name.trim().to_string();
                    r.description = r.description.trim().to_string();
                    if r.name.is_empty() || r.name.chars().count() > MAX_ROUTE_NAME || !names.insert(r.name.clone()) {
                        return Err(format!(
                            "every route needs a name of its own (at most {MAX_ROUTE_NAME} characters)"
                        ));
                    }
                    if r.description.chars().count() > MAX_ROUTE_DESCRIPTION {
                        return Err(format!(
                            "the description of a route has at most {MAX_ROUTE_DESCRIPTION} characters"
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A wire from an output (`port`) of one node to another node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub port: String,
    pub to: String,
}

impl Graph {
    pub fn index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// The node the wire of an output leads to.
    pub fn target(&self, from: &str, port: &str) -> Option<usize> {
        self.edges.iter().find(|e| e.from == from && e.port == port).and_then(|e| self.index(&e.to))
    }

    pub fn start(&self) -> Option<usize> {
        let start = self.nodes.iter().find(|n| n.kind == Kind::Start)?;
        self.target(&start.id, "out")
    }

    /// The nodes requests can reach, nearest to the start first.
    pub fn reached(&self) -> Vec<&Node> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut next: VecDeque<usize> = self.start().into_iter().collect();
        while let Some(i) = next.pop_front() {
            if !seen.insert(i) {
                continue;
            }
            let n = &self.nodes[i];
            next.extend(n.kind.ports().iter().filter_map(|p| self.target(&n.id, p)));
            found.push(n);
        }
        found
    }

    /// The models requests can reach, nearest to the start first. Those that only route
    /// are not among them.
    pub fn models(&self) -> Vec<(Uuid, &str)> {
        let mut found = Vec::new();
        for n in self.reached() {
            if let Kind::Model { credential_id, model } = &n.kind {
                if !found.contains(&(*credential_id, model.as_str())) {
                    found.push((*credential_id, model.as_str()));
                }
            }
        }
        found
    }

    /// The System One models of all routers, connected or not.
    pub fn deciders(&self) -> HashSet<(Uuid, &str)> {
        self.nodes
            .iter()
            .filter_map(|n| match &n.kind {
                Kind::Router { credential_id, model, .. } => Some((*credential_id, model.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Every provider of a model node in the graph, connected or not.
    pub fn credentials(&self) -> HashSet<Uuid> {
        self.nodes
            .iter()
            .filter_map(|n| match n.kind {
                Kind::Model { credential_id, .. } => Some(credential_id),
                _ => None,
            })
            .collect()
    }

    /// Tidy the graph and refuse one that cannot run.
    pub fn check(&mut self) -> Result<(), String> {
        if self.nodes.len() > MAX_NODES {
            return Err(format!("a model rule has at most {MAX_NODES} nodes"));
        }
        let mut ids = HashSet::new();
        for n in &mut self.nodes {
            if n.id.is_empty() || n.id.len() > 40 || !ids.insert(n.id.clone()) {
                return Err("every node needs an id of its own (at most 40 characters)".into());
            }
            if !n.x.is_finite() || !n.y.is_finite() || n.x.abs() > 1e6 || n.y.abs() > 1e6 {
                return Err(format!("node {} is out of bounds", n.id));
            }
            n.kind.check()?;
        }
        if self.nodes.iter().filter(|n| n.kind == Kind::Start).count() != 1 {
            return Err("a model rule has exactly one start node".into());
        }
        let mut outputs = HashSet::new();
        for e in &self.edges {
            let (Some(from), Some(to)) = (self.index(&e.from), self.index(&e.to)) else {
                return Err(format!("a wire from {} leads to a node that is not there", e.from));
            };
            if !self.nodes[from].kind.ports().contains(&e.port) {
                return Err(format!("node {} has no output {}", e.from, e.port));
            }
            if from == to || self.nodes[to].kind == Kind::Start {
                return Err("a wire cannot lead back to its own node or to the start".into());
            }
            if !outputs.insert((e.from.as_str(), e.port.as_str())) {
                return Err(format!("output {} of node {} has two wires", e.port, e.from));
            }
        }
        if self.models().is_empty() {
            return Err("connect the start to a model first".into());
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// A graph from `"from.port>to"` wires; ids starting with `s` are splits with `weights`.
    pub fn graph(models: &[&str], splits: &[(&str, &[u32], OnLimit)], wires: &[&str]) -> Graph {
        let node = |id: &str, kind| Node { id: id.into(), kind, x: 0.0, y: 0.0 };
        let mut nodes = vec![node("start", Kind::Start)];
        nodes.extend(models.iter().map(|m| node(m, Kind::Model { credential_id: Uuid::nil(), model: m.to_string() })));
        nodes.extend(splits.iter().map(|(s, w, l)| node(s, Kind::Split { weights: w.to_vec(), on_limit: *l })));
        let edges = wires
            .iter()
            .map(|w| {
                let (out, to) = w.split_once('>').unwrap();
                let (from, port) = out.split_once('.').unwrap();
                Edge { from: from.into(), port: port.into(), to: to.into() }
            })
            .collect();
        Graph { nodes, edges }
    }

    /// A router with a route per name.
    pub fn router(names: &[&str], min_probability: f64, on_limit: OnLimit) -> Kind {
        let routes = names.iter().map(|n| Route { name: n.to_string(), description: String::new() }).collect();
        let (credential_id, model) = (Uuid::nil(), "decides".into());
        Kind::Router { credential_id, model, instructions: String::new(), routes, min_probability, on_limit }
    }

    /// `graph` with a router `r` in it.
    pub fn routed(models: &[&str], r: Kind, wires: &[&str]) -> Graph {
        let mut g = graph(models, &[("r", &[1], OnLimit::Next)], wires);
        let at = g.index("r").unwrap();
        g.nodes[at].kind = r;
        g
    }

    #[test]
    fn a_router_has_an_output_per_route_and_one_more() {
        let id = Uuid::new_v4();
        let mut g: Graph = serde_json::from_value(json!({
            "nodes": [
                { "id": "start", "type": "start" },
                { "id": "r", "type": "router", "credential_id": id, "model": " jev-latest ", "min_probability": 0.6,
                  "routes": [{ "name": " hard ", "description": "Needs thought" }, { "name": "easy" }] },
                { "id": "a", "type": "model", "credential_id": id, "model": "big" },
                { "id": "b", "type": "model", "credential_id": id, "model": "small" },
            ],
            "edges": [
                { "from": "start", "port": "out", "to": "r" },
                { "from": "r", "port": "0", "to": "a" },
                { "from": "r", "port": "else", "to": "b" },
            ],
        }))
        .unwrap();
        g.check().unwrap();
        // What routes is not what agents run on.
        assert_eq!(g.models(), [(id, "big"), (id, "small")]);
        assert_eq!(g.deciders(), HashSet::from([(id, "jev-latest")]));
        let Kind::Router { routes, on_limit, .. } = &g.nodes[1].kind else { unreachable!() };
        assert_eq!((routes[0].name.as_str(), *on_limit), ("hard", OnLimit::Next));
        assert_eq!(serde_json::from_value::<Graph>(json!(g)).unwrap(), g);

        let refused = |names: &[&str], min: f64, port: &str, why: &str| {
            let wires = ["start.out>r", "r.0>a", &format!("r.{port}>a")];
            let e = routed(&["a"], router(names, min, OnLimit::Next), &wires).check().unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        refused(&["x"], 0.0, "else", "2 to 10 routes");
        refused(&["x", " x"], 0.0, "else", "name of its own");
        refused(&["x", ""], 0.0, "else", "name of its own");
        refused(&["x", "y"], 1.5, "else", "between 0 and 1");
        refused(&["x", "y"], f64::NAN, "else", "between 0 and 1");
        refused(&["x", "y"], 0.0, "2", "no output 2");
    }

    #[test]
    fn reads_what_the_editor_writes() {
        let id = Uuid::new_v4();
        let mut g: Graph = serde_json::from_value(json!({
            "nodes": [
                { "id": "start", "type": "start", "x": 0, "y": 0 },
                { "id": "s", "type": "split", "x": 280, "y": 0, "weights": [3, 1] },
                { "id": "a", "type": "model", "x": 600.5, "y": -80, "credential_id": id, "model": " big " },
            ],
            "edges": [{ "from": "start", "port": "out", "to": "s" }, { "from": "s", "port": "1", "to": "a" }],
        }))
        .unwrap();
        g.check().unwrap();
        assert_eq!(g.models(), vec![(id, "big")]);
        assert_eq!(g.nodes[1].kind, Kind::Split { weights: vec![3, 1], on_limit: OnLimit::Next });
        assert_eq!(serde_json::from_value::<Graph>(json!(g)).unwrap(), g);
    }

    #[test]
    fn models_are_listed_from_the_start_and_only_connected_ones() {
        let g = graph(
            &["a", "b", "c", "alone"],
            &[("s", &[1, 1], OnLimit::Next)],
            &["start.out>s", "s.0>a", "s.1>b", "a.fail>c", "c.fail>a"],
        );
        assert_eq!(g.models().into_iter().map(|m| m.1).collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    #[test]
    fn refuses_graphs_that_cannot_run() {
        let next = OnLimit::Next;
        let refused = |mut g: Graph, why: &str| {
            let e = g.check().unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        refused(graph(&["a"], &[], &[]), "connect the start");
        refused(graph(&["a"], &[("s", &[1], next)], &["start.out>s"]), "connect the start");
        refused(graph(&["a", "b"], &[], &["start.out>a", "a.fail>b", "a.fail>a"]), "own node");
        refused(graph(&["a", "b"], &[], &["start.out>a", "start.out>b"]), "two wires");
        refused(graph(&["a"], &[], &["start.out>a", "a.fail>start"]), "to the start");
        refused(graph(&["a"], &[], &["start.out>a", "a.out>a"]), "no output");
        refused(graph(&["a"], &[], &["start.out>gone"]), "not there");
        refused(graph(&["a", "a"], &[], &["start.out>a"]), "id of its own");
        refused(graph(&["a"], &[("s", &[0], next)], &["start.out>a"]), "weights");
        refused(graph(&["a"], &[("s", &[], next)], &["start.out>a"]), "branches");
        // Going round is fine: a failed model is not tried twice.
        graph(&["a", "b"], &[], &["start.out>a", "a.limit>b", "b.limit>a"]).check().unwrap();
    }
}
