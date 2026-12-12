//! Idea relationships within one project channel.

use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct IdeaId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Relation {
    DerivedFrom,
    InspiredBy,
    Combines,
    Contradicts,
    Replicates,
    RelatedTo,
}

impl Relation {
    pub fn is_lineage(self) -> bool {
        match self {
            Self::DerivedFrom | Self::InspiredBy | Self::Combines => true,
            Self::Contradicts | Self::Replicates | Self::RelatedTo => false,
        }
    }
}

/// The subject is the child in "child derived from parent".
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Link {
    pub subject: IdeaId,
    pub relation: Relation,
    pub object: IdeaId,
}

#[derive(Debug, Eq, PartialEq)]
pub enum LinkError {
    UnknownIdea(IdeaId),
    SelfLink,
    Cycle,
}

/// An in-memory snapshot. The caller supplies the channel's authorized idea set.
pub struct IdeaGraph {
    outgoing: BTreeMap<IdeaId, BTreeSet<(Relation, IdeaId)>>,
}

impl IdeaGraph {
    pub fn new(ideas: impl IntoIterator<Item = IdeaId>) -> Self {
        Self {
            outgoing: ideas.into_iter().map(|id| (id, BTreeSet::new())).collect(),
        }
    }

    pub fn contains(&self, id: IdeaId) -> bool {
        self.outgoing.contains_key(&id)
    }

    pub fn links(&self) -> impl Iterator<Item = Link> + '_ {
        self.outgoing.iter().flat_map(|(&subject, edges)| {
            edges.iter().map(move |&(relation, object)| Link {
                subject,
                relation,
                object,
            })
        })
    }

    /// Returns false on an exact retry. Rejection leaves the snapshot unchanged.
    pub fn insert(&mut self, link: Link) -> Result<bool, LinkError> {
        for id in [link.subject, link.object] {
            if !self.contains(id) {
                return Err(LinkError::UnknownIdea(id));
            }
        }
        if link.subject == link.object {
            return Err(LinkError::SelfLink);
        }
        if link.relation.is_lineage() && self.reaches_ancestor(link.object, link.subject) {
            return Err(LinkError::Cycle);
        }
        Ok(self
            .outgoing
            .entry(link.subject)
            .or_default()
            .insert((link.relation, link.object)))
    }

    fn reaches_ancestor(&self, start: IdeaId, target: IdeaId) -> bool {
        let mut pending = vec![start];
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if id == target {
                return true;
            }
            if seen.insert(id) {
                pending.extend(
                    self.outgoing[&id]
                        .iter()
                        .filter(|(relation, _)| relation.is_lineage())
                        .map(|(_, object)| *object),
                );
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{Relation::*, *};

    fn link(subject: u64, relation: Relation, object: u64) -> Link {
        Link {
            subject: IdeaId(subject),
            relation,
            object: IdeaId(object),
        }
    }

    #[test]
    fn rejects_indirect_cycles_across_lineage_kinds_but_allows_counterevidence() {
        let mut graph = IdeaGraph::new((1..=3).map(IdeaId));
        graph.insert(link(2, DerivedFrom, 1)).unwrap();
        graph.insert(link(3, InspiredBy, 2)).unwrap();
        assert_eq!(graph.insert(link(1, Combines, 3)), Err(LinkError::Cycle));
        assert_eq!(graph.insert(link(1, Contradicts, 3)), Ok(true));
        assert_eq!(graph.insert(link(3, Combines, 1)), Ok(true));
        assert_eq!(graph.links().count(), 4);
    }

    #[test]
    fn rejects_invalid_endpoints_and_deduplicates_retries() {
        let mut graph = IdeaGraph::new([IdeaId(1), IdeaId(2)]);
        assert_eq!(
            graph.insert(link(1, RelatedTo, 1)),
            Err(LinkError::SelfLink)
        );
        assert_eq!(
            graph.insert(link(3, Replicates, 1)),
            Err(LinkError::UnknownIdea(IdeaId(3)))
        );
        assert_eq!(graph.insert(link(2, DerivedFrom, 1)), Ok(true));
        assert_eq!(graph.insert(link(2, DerivedFrom, 1)), Ok(false));
        assert_eq!(graph.links().count(), 1);
    }
}
