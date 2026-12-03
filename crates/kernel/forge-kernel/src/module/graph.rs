use super::descriptor::{DependencyKind, ModuleDescriptor};
use super::error::{ModuleError, ModuleResult};
use crate::core::ModuleId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Kahn topological sort with stable ModuleId ordering within the same rank.
///
/// Edges come from:
/// 1. Explicit `ModuleDescriptor::dependencies` (`depends_on`)
/// 2. Seam wiring: every `requires` seam must be satisfied by a provider in the
///    same set; each provider → consumer edge is added (ADR-021).
pub fn topological_order(descriptors: &[ModuleDescriptor]) -> ModuleResult<Vec<ModuleId>> {
    let mut ids: BTreeSet<ModuleId> = BTreeSet::new();
    for d in descriptors {
        if !ids.insert(d.id.clone()) {
            return Err(ModuleError::DuplicateModule(d.id.clone()));
        }
    }

    let present: BTreeSet<ModuleId> = ids.clone();

    // seam → provider module ids
    let mut providers: BTreeMap<String, Vec<ModuleId>> = BTreeMap::new();
    for d in descriptors {
        for seam in &d.provides {
            providers
                .entry(seam.clone())
                .or_default()
                .push(d.id.clone());
        }
    }

    // edge: dependency → module (dependency must come first)
    let mut indegree: BTreeMap<ModuleId, usize> = ids.iter().cloned().map(|id| (id, 0)).collect();
    let mut forward: BTreeMap<ModuleId, Vec<ModuleId>> =
        ids.iter().cloned().map(|id| (id, Vec::new())).collect();

    let mut add_edge = |from: &ModuleId, to: &ModuleId| {
        let succs = forward.get_mut(from).expect("from present");
        if !succs.contains(to) {
            succs.push(to.clone());
            *indegree.get_mut(to).expect("to present") += 1;
        }
    };

    for d in descriptors {
        for dep in &d.dependencies {
            if !present.contains(&dep.id) {
                if dep.kind == DependencyKind::Required {
                    return Err(ModuleError::MissingDependency {
                        module: d.id.clone(),
                        dependency: dep.id.clone(),
                    });
                }
                continue;
            }
            add_edge(&dep.id, &d.id);
        }

        for seam in &d.requires {
            let Some(provs) = providers.get(seam) else {
                return Err(ModuleError::MissingSeam {
                    module: d.id.clone(),
                    seam: seam.clone(),
                });
            };
            if provs.is_empty() {
                return Err(ModuleError::MissingSeam {
                    module: d.id.clone(),
                    seam: seam.clone(),
                });
            }
            for p in provs {
                if p == &d.id {
                    return Err(ModuleError::DependencyCycle {
                        chain: format!("{} requires self-provided seam `{seam}`", d.id),
                    });
                }
                add_edge(p, &d.id);
            }
        }
    }

    for succs in forward.values_mut() {
        succs.sort();
    }

    let mut queue: VecDeque<ModuleId> = indegree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(id, _)| id.clone())
        .collect();
    // stable
    let mut zero: Vec<_> = queue.drain(..).collect();
    zero.sort();
    queue.extend(zero);

    let mut order = Vec::new();
    while let Some(id) = queue.pop_front() {
        order.push(id.clone());
        let mut next_zeros = Vec::new();
        if let Some(succs) = forward.get(&id) {
            for succ in succs {
                let deg = indegree.get_mut(succ).unwrap();
                *deg -= 1;
                if *deg == 0 {
                    next_zeros.push(succ.clone());
                }
            }
        }
        next_zeros.sort();
        queue.extend(next_zeros);
    }

    if order.len() != ids.len() {
        let remaining: Vec<_> = indegree
            .into_iter()
            .filter(|(_, d)| *d > 0)
            .map(|(id, _)| id.to_string())
            .collect();
        return Err(ModuleError::DependencyCycle {
            chain: remaining.join(" → "),
        });
    }

    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::ModuleDescriptor;

    #[test]
    fn seam_requires_orders_after_provider() {
        let descs = vec![
            ModuleDescriptor::new("forge.module.orders")
                .provides("biz.orders")
                .requires("admin.system"),
            ModuleDescriptor::new("forge.module.system").provides("admin.system"),
        ];
        let order = topological_order(&descs).expect("order");
        assert_eq!(
            order,
            vec![
                ModuleId::new("forge.module.system"),
                ModuleId::new("forge.module.orders"),
            ]
        );
    }

    #[test]
    fn missing_seam_fails() {
        let descs = vec![ModuleDescriptor::new("forge.module.orders").requires("admin.system")];
        let err = topological_order(&descs).expect_err("missing");
        assert!(matches!(err, ModuleError::MissingSeam { .. }));
    }
}
