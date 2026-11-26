use crate::error::{DiError, DiResult};
use crate::key::ServiceKey;
use crate::lifetime::ServiceLifetime;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub(crate) struct GraphNode {
    pub key: ServiceKey,
    pub lifetime: ServiceLifetime,
    pub deps: Vec<ServiceKey>,
}

/// Build-time checks: missing deps, cycles, singleton capturing scoped (incl. transitive).
pub(crate) fn validate(nodes: &[GraphNode]) -> DiResult<()> {
    let index: HashMap<&ServiceKey, &GraphNode> = nodes.iter().map(|n| (&n.key, n)).collect();

    for node in nodes {
        for dep in &node.deps {
            if !index.contains_key(dep) {
                return Err(DiError::MissingDependency {
                    consumer: node.key.clone(),
                    dependency: dep.clone(),
                });
            }
        }
    }

    detect_cycles(nodes)?;
    check_lifetime_chains(nodes, &index)?;
    Ok(())
}

fn detect_cycles(nodes: &[GraphNode]) -> DiResult<()> {
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let index: HashMap<&ServiceKey, &GraphNode> = nodes.iter().map(|n| (&n.key, n)).collect();

    for node in nodes {
        if visited.contains(&node.key) {
            continue;
        }
        let mut stack = Vec::new();
        dfs_cycle(node, &index, &mut visiting, &mut visited, &mut stack)?;
    }
    Ok(())
}

fn dfs_cycle<'a>(
    node: &'a GraphNode,
    index: &HashMap<&ServiceKey, &'a GraphNode>,
    visiting: &mut HashSet<ServiceKey>,
    visited: &mut HashSet<ServiceKey>,
    stack: &mut Vec<ServiceKey>,
) -> DiResult<()> {
    if visited.contains(&node.key) {
        return Ok(());
    }
    if !visiting.insert(node.key.clone()) {
        let start = stack
            .iter()
            .position(|k| k == &node.key)
            .unwrap_or(0);
        let mut chain: Vec<String> = stack[start..].iter().map(|k| k.to_string()).collect();
        chain.push(node.key.to_string());
        return Err(DiError::CircularDependency {
            chain: chain.join(" → "),
        });
    }

    stack.push(node.key.clone());
    for dep_key in &node.deps {
        if let Some(dep) = index.get(dep_key) {
            dfs_cycle(dep, index, visiting, visited, stack)?;
        }
    }
    stack.pop();
    visiting.remove(&node.key);
    visited.insert(node.key.clone());
    Ok(())
}

fn check_lifetime_chains(
    nodes: &[GraphNode],
    index: &HashMap<&ServiceKey, &GraphNode>,
) -> DiResult<()> {
    for node in nodes {
        if node.lifetime != ServiceLifetime::Singleton {
            continue;
        }
        if let Some(scoped) = reaches_scoped(node, index, &mut HashSet::new()) {
            return Err(DiError::LifetimeViolation {
                consumer: node.key.clone(),
                consumer_lt: ServiceLifetime::Singleton,
                dependency: scoped,
                dependency_lt: ServiceLifetime::Scoped,
            });
        }
    }
    Ok(())
}

fn reaches_scoped(
    node: &GraphNode,
    index: &HashMap<&ServiceKey, &GraphNode>,
    seen: &mut HashSet<ServiceKey>,
) -> Option<ServiceKey> {
    if !seen.insert(node.key.clone()) {
        return None;
    }
    for dep_key in &node.deps {
        let dep = index.get(dep_key)?;
        if dep.lifetime == ServiceLifetime::Scoped {
            return Some(dep.key.clone());
        }
        if let Some(hit) = reaches_scoped(dep, index, seen) {
            return Some(hit);
        }
    }
    None
}
