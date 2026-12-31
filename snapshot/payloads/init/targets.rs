//! Resolve and retain target membership and readiness edges. The init
//! supervisor alone mutates selection for its current login generation.
use super::{
    Budget, Result, Storage,
    config::{Condition, Config, DesktopRole, Scope, Signal, Target},
};
use core::cell::Cell;

pub(super) struct Record {
    pub name: Storage<u8>,
    pub file: Storage<u8>,
    pub target: Target,
}

#[derive(Clone, Copy)]
struct Requirement {
    node: usize,
    signal: Signal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    Default,
    GraphicalStartup,
    Member,
}

struct Node<'a> {
    name: &'a [u8],
    compositor: bool,
    state: State,
}

struct State {
    scope: Scope,
    target: bool,
    enabled: bool,
    root: Root,
    member: bool,
    members: Storage<usize>,
    after: Storage<Requirement>,
    binds_to: Storage<Requirement>,
    selected: Cell<bool>,
    ready: Cell<u8>,
}

impl State {
    fn new(scope: Scope, target: bool, enabled: bool, root: Root) -> Self {
        Self {
            scope,
            target,
            enabled,
            root,
            member: false,
            members: Storage::new(),
            after: Storage::new(),
            binds_to: Storage::new(),
            selected: Cell::new(false),
            ready: Cell::new(0),
        }
    }
}

pub(super) struct Plan {
    states: Storage<State>,
    membership_order: Storage<usize>,
    readiness_order: Storage<usize>,
    defined: [bool; 4],
}

#[derive(Clone, Copy)]
pub(super) struct Service<'a> {
    pub name: &'a [u8],
    pub file: &'a [u8],
    pub config: &'a Config,
}

impl Plan {
    pub(super) fn resolve<'a>(
        jobs: impl Iterator<Item = Service<'a>> + Clone,
        records: &[Record],
    ) -> Result<Self> {
        let mut budget = Budget::default();
        let mut nodes = Storage::new();
        for job in jobs.clone() {
            nodes.push(
                Node {
                    name: job.name,
                    compositor: job.config.desktop_role == DesktopRole::Compositor,
                    state: State::new(
                        job.config.scope,
                        false,
                        job.config.enabled && job.config.policy != super::config::Policy::Ignore,
                        Root::Member,
                    ),
                },
                &mut budget,
            )?;
        }
        let service_count = nodes.len();
        let mut defined = [false; 4];
        for record in records {
            let scope = record.target.scope;
            let root = match (scope, &*record.name) {
                (Scope::Boot, b"text-console")
                | (Scope::Login, b"graphical-session")
                | (Scope::Request, b"greeter-request")
                | (Scope::Maintenance, b"maintenance") => {
                    defined[scope as usize] = true;
                    Root::Default
                }
                (Scope::Login, b"graphical-startup") => Root::GraphicalStartup,
                _ => Root::Member,
            };
            nodes.push(
                Node {
                    name: &record.name,
                    compositor: false,
                    state: State::new(scope, true, true, root),
                },
                &mut budget,
            )?;
        }
        for (i, node) in nodes.iter().enumerate() {
            if nodes[..i].iter().any(|prior| prior.name == node.name) {
                return Err(-17);
            }
        }
        for (i, record) in (service_count..).zip(records) {
            for name in record.target.members.iter() {
                let n = find(&nodes, i, &record.file[name.clone()])?;
                nodes[i].state.members.push(n, &mut budget)?;
                nodes[n].state.member = true;
            }
            for condition in record.target.ready_after.iter() {
                add_condition(&mut nodes, i, &record.file, condition, false, &mut budget)?;
            }
        }
        for (i, job) in jobs.enumerate() {
            for (conditions, binds) in [(&job.config.after, false), (&job.config.binds_to, true)] {
                for condition in conditions.iter() {
                    add_condition(&mut nodes, i, job.file, condition, binds, &mut budget)?;
                }
            }
        }

        // Membership and readiness are independent graphs. A target can
        // select a service that waits for the target's own readiness.
        let membership_order = ordered(&nodes, &mut budget, |node, done| {
            node.state.members.iter().all(|&m| done[m])
        })?;
        let readiness_order = ordered(&nodes, &mut budget, |node, done| {
            node.state
                .after
                .iter()
                .chain(node.state.binds_to.iter())
                .all(|dep| done[dep.node])
        })?;
        let mut states = Storage::new();
        states.reserve(nodes.len(), &mut budget)?;
        for node in nodes.iter_mut() {
            let state = &mut node.state;
            states.push(
                core::mem::replace(state, State::new(state.scope, false, false, Root::Member)),
                &mut budget,
            )?;
        }
        let plan = Self {
            states,
            membership_order,
            readiness_order,
            defined,
        };
        plan.select_graphical_startup(true);
        if nodes
            .iter()
            .zip(plan.states.iter())
            .filter(|(node, state)| node.compositor && state.enabled && state.selected.get())
            .count()
            > 1
        {
            return Err(-17);
        }
        for node in plan.states.iter().filter(|node| node.selected.get()) {
            if node
                .after
                .iter()
                .chain(node.binds_to.iter())
                .any(|dep| !plan.states[dep.node].selected.get())
            {
                return Err(-2);
            }
        }
        Ok(plan)
    }

    /// Admit or release the optional graphical startup root independently
    /// of the graphical session root. Recompute reachability in place so
    /// releasing a root cannot fail or remove another root's membership.
    pub(super) fn select_graphical_startup(&self, startup: bool) {
        for node in self.states.iter() {
            let selected = match node.root {
                Root::Default => true,
                Root::GraphicalStartup => startup,
                Root::Member => {
                    !node.target
                        && (!self.defined[node.scope as usize]
                            || (node.scope == Scope::Boot && !node.member))
                }
            };
            node.selected.set(selected);
        }
        for &i in self.membership_order.iter().rev() {
            if self.states[i].selected.get() {
                for &member in self.states[i].members.iter() {
                    self.states[member].selected.set(true);
                }
            }
        }
        for &i in self.readiness_order.iter() {
            let node = &self.states[i];
            let mut ready = 0;
            for flags in 0..4 {
                if node.enabled
                    && node.selected.get()
                    && node
                        .after
                        .iter()
                        .chain(node.binds_to.iter())
                        .all(|dep| self.condition_ready(dep, flags))
                {
                    ready |= 1 << flags;
                }
            }
            node.ready.set(ready);
        }
    }

    fn condition_ready(&self, dep: &Requirement, flags: usize) -> bool {
        self.states[dep.node].ready.get() & (1 << flags) != 0
            && match dep.signal {
                Signal::Target => true,
                Signal::Attachment => flags & 1 != 0,
                Signal::Desktop => flags & 2 != 0,
            }
    }

    pub(super) fn selected(&self, index: usize, _scope: Scope) -> bool {
        self.states[index].selected.get()
    }

    pub(super) fn ready(&self, index: usize, attachment: bool, desktop: bool) -> bool {
        let flags = usize::from(attachment) | (usize::from(desktop) << 1);
        self.states[index].ready.get() & (1 << flags) != 0
    }

    pub(super) fn bindings_ready(&self, index: usize, attachment: bool, desktop: bool) -> bool {
        let flags = usize::from(attachment) | (usize::from(desktop) << 1);
        self.states[index]
            .binds_to
            .iter()
            .all(|dep| self.condition_ready(dep, flags))
    }
}

fn find(nodes: &[Node<'_>], source: usize, name: &[u8]) -> Result<usize> {
    let target = nodes.iter().position(|node| node.name == name).ok_or(-2)?;
    if nodes[source].state.scope != nodes[target].state.scope {
        return Err(-22);
    }
    Ok(target)
}

fn add_condition(
    nodes: &mut [Node<'_>],
    source: usize,
    file: &[u8],
    condition: &Condition,
    binds: bool,
    budget: &mut Budget,
) -> Result<()> {
    let node = find(nodes, source, &file[condition.name.clone()])?;
    let provider = &nodes[node];
    if !(match condition.signal {
        Signal::Target => provider.state.target,
        Signal::Attachment | Signal::Desktop => provider.compositor,
    }) {
        return Err(-22);
    }
    let source = &mut nodes[source].state;
    let edges = if binds {
        &mut source.binds_to
    } else {
        &mut source.after
    };
    edges.push(
        Requirement {
            node,
            signal: condition.signal,
        },
        budget,
    )
}

fn ordered(
    nodes: &[Node<'_>],
    budget: &mut Budget,
    resolved: impl Fn(&Node<'_>, &[bool]) -> bool,
) -> Result<Storage<usize>> {
    let mut done = Storage::<bool>::new();
    for _ in nodes {
        done.push(false, budget)?;
    }
    let mut order = Storage::new();
    order.reserve(nodes.len(), budget)?;
    while order.len() < nodes.len() {
        let before = order.len();
        for (i, node) in nodes.iter().enumerate() {
            if !done[i] && resolved(node, &done) {
                done[i] = true;
                order.push(i, budget)?;
            }
        }
        if order.len() == before {
            return Err(-40);
        }
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse, parse_target};

    fn record(name: &[u8], json: &[u8]) -> Record {
        let mut budget = Budget::default();
        let mut stored_name = Storage::new();
        let mut file = Storage::new();
        for &byte in name {
            stored_name.push(byte, &mut budget).unwrap();
        }
        for &byte in json {
            file.push(byte, &mut budget).unwrap();
        }
        let target = parse_target(&mut file, &mut budget).unwrap();
        Record {
            name: stored_name,
            file,
            target,
        }
    }

    #[test]
    fn resolves_shared_members_and_generation_readiness() {
        let names = [
            b"desktop".as_slice(),
            b"desktop-shell",
            b"login-actions",
            b"runasd",
        ];
        let mut files: Vec<_> = names
            .iter()
            .map(|name| {
                let name = std::str::from_utf8(name).unwrap();
                std::fs::read(format!("config/init/{name}.jsonc")).unwrap()
            })
            .collect();
        let configs: Vec<_> = files
            .iter_mut()
            .map(|file| parse(file, &mut Budget::default()).unwrap())
            .collect();
        let definitions = names
            .iter()
            .zip(&files)
            .zip(&configs)
            .map(|((&name, file), config)| Service { name, file, config });
        let targets = [
            record(
                b"graphical-session",
                br#"{"version":2,"scope":"login",
                "members":["desktop","desktop-shell","login-actions","runasd","shared"],
                "ready_after":[{"service":"desktop","ready":"public-desktop"}]}"#,
            ),
            record(
                b"shared",
                br#"{"version":2,"scope":"login","members":["desktop-shell"]}"#,
            ),
        ];
        let plan = Plan::resolve(definitions, &targets).unwrap();
        assert!(plan.selected(1, Scope::Login));
        assert!(!plan.ready(1, false, false));
        assert!(plan.ready(1, true, false));
        assert!(!plan.ready(2, true, false));
        assert!(plan.ready(2, true, true));
        // A new generation cannot satisfy either dependency with the old
        // generation's signals.
        assert!(!plan.ready(2, false, false));
    }

    #[test]
    fn releasing_startup_target_preserves_shared_members_and_separates_bindings() {
        let mut file = br#"{"version":2,"scope":"login","start":"login",
            "path":"/bin/echo","args":[],"grants":[],"wait":"once"}"#
            .to_vec();
        let mut after_file = file.clone();
        after_file.splice(
            1..1,
            br#""after":[{"target":"graphical-startup"}],"#.iter().copied(),
        );
        let mut bound_file = file.clone();
        bound_file.splice(
            1..1,
            br#""binds_to":[{"target":"graphical-startup"}],"#.iter().copied(),
        );
        let config = parse(&mut file, &mut Budget::default()).unwrap();
        let after = parse(&mut after_file, &mut Budget::default()).unwrap();
        let bound = parse(&mut bound_file, &mut Budget::default()).unwrap();
        let definitions = [
            Service {
                name: b"shared",
                file: &file,
                config: &config,
            },
            Service {
                name: b"transient",
                file: &file,
                config: &config,
            },
            Service {
                name: b"after",
                file: &after_file,
                config: &after,
            },
            Service {
                name: b"bound",
                file: &bound_file,
                config: &bound,
            },
        ];
        let records = [
            record(
                b"graphical-session",
                br#"{"version":2,"scope":"login","members":["shared","after","bound"]}"#,
            ),
            record(
                b"graphical-startup",
                br#"{"version":2,"scope":"login","members":["shared","transient"]}"#,
            ),
        ];
        let plan = Plan::resolve(definitions.into_iter(), &records).unwrap();
        for i in 0..definitions.len() {
            assert!(plan.ready(i, false, false));
        }
        plan.select_graphical_startup(false);
        assert!(plan.selected(0, Scope::Login));
        assert!(!plan.selected(1, Scope::Login));
        assert!(!plan.ready(2, true, true));
        assert!(plan.bindings_ready(2, true, true));
        assert!(!plan.bindings_ready(3, true, true));
        plan.select_graphical_startup(true);
        assert!(plan.ready(1, false, false));
    }

    #[test]
    fn compositor_uniqueness_counts_only_enabled_members() {
        let mut file = std::fs::read("config/init/desktop.jsonc").unwrap();
        let primary = parse(&mut file, &mut Budget::default()).unwrap();
        let mut standby_file = file.clone();
        let mut standby = parse(&mut standby_file, &mut Budget::default()).unwrap();
        let target = record(
            b"graphical-session",
            br#"{"version":2,"scope":"login","members":["desktop","standby"]}"#,
        );
        for enabled in [false, true] {
            standby.enabled = enabled;
            let result = Plan::resolve(
                [
                    Service {
                        name: b"desktop",
                        file: &file,
                        config: &primary,
                    },
                    Service {
                        name: b"standby",
                        file: &standby_file,
                        config: &standby,
                    },
                ]
                .into_iter(),
                core::slice::from_ref(&target),
            );
            if enabled {
                assert!(matches!(result, Err(-17)));
            } else {
                assert!(result.is_ok());
            }
        }
    }

    #[test]
    fn rejects_missing_mismatched_and_cyclic_edges() {
        let boot = |raw| record(b"text-console", raw);
        for (records, errno) in [
            (
                vec![boot(
                    br#"{"version":2,"scope":"boot","members":["absent"]}"#,
                )],
                -2,
            ),
            (
                vec![boot(
                    br#"{"version":2,"scope":"boot","members":["text-console"]}"#,
                )],
                -40,
            ),
            (
                vec![boot(
                    br#"{"version":2,"scope":"boot","members":[],
                "ready_after":[{"target":"text-console"}]}"#,
                )],
                -40,
            ),
            (
                vec![
                    boot(br#"{"version":2,"scope":"boot","members":["maintenance"]}"#),
                    record(
                        b"maintenance",
                        br#"{"version":2,"scope":"maintenance","members":[]}"#,
                    ),
                ],
                -22,
            ),
        ] {
            assert!(
                matches!(Plan::resolve(core::iter::empty(), &records), Err(code) if code == errno)
            );
        }
    }
}
