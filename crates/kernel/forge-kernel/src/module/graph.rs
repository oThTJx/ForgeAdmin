use super::descriptor::{DependencyKind, ModuleDescriptor};
use super::error::{ModuleError, ModuleResult};
use crate::core::ModuleId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Kahn topological sort with stable ModuleId ordering within the same rank.
pub fn topological_order(descriptors: &[ModuleDescriptor]) -> ModuleResult<Vec<ModuleId>> {
    let mut ids: BTreeSet<ModuleId> = BTreeSet::new();
    for d in descriptors {
        if !ids.insert(d.id.clone()) {
            return Err(ModuleError::DuplicateModule(d.id.clone()));
        }
    }

    let present: BTreeSet<ModuleId> = ids.clone();

    // edge: dependency ?? module (dependency must come first)
    let mut indegree: BTreeMap<ModuleId, usize> = ids.iter().cloned().map(|id| (id, 0)).collect();
    let mut forward: BTreeMap<ModuleId, Vec<ModuleId>> =
        ids.iter().cloned().map(|id| (id, Vec::new())).collect();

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
            forward.get_mut(&dep.id).unwrap().push(d.id.clone());
            *indegree.get_mut(&d.id).unwrap() += 1;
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
            chain: remaining.join(" ? "),
        });
    }

    Ok(order)
}
