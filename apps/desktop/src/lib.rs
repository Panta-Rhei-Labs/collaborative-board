//! Presentation state for the desktop graph inspector.

use collaborative_board_domain::{IdeaGraph, IdeaId, Link};
use std::collections::BTreeSet;

/// Immediate neighbors for the selected thread. Evidence retains its direction.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Neighborhood {
    pub parents: BTreeSet<IdeaId>,
    pub children: BTreeSet<IdeaId>,
    pub overlays: Vec<Link>,
}

impl Neighborhood {
    pub fn for_idea(graph: &IdeaGraph, selected: IdeaId) -> Option<Self> {
        if !graph.contains(selected) {
            return None;
        }
        let mut view = Self::default();
        for link in graph
            .links()
            .filter(|l| l.subject == selected || l.object == selected)
        {
            if !link.relation.is_lineage() {
                view.overlays.push(link);
            } else if link.subject == selected {
                view.parents.insert(link.object);
            } else {
                view.children.insert(link.subject);
            }
        }
        Some(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collaborative_board_domain::Relation::*;

    #[test]
    fn separates_parents_children_and_evidence_and_excludes_unrelated_edges() {
        let mut graph = IdeaGraph::new((1..=5).map(IdeaId));
        for (subject, relation, object) in [
            (3, Combines, 1),
            (3, Combines, 2),
            (4, DerivedFrom, 3),
            (1, Contradicts, 3),
            (5, RelatedTo, 2),
        ] {
            graph
                .insert(Link {
                    subject: IdeaId(subject),
                    relation,
                    object: IdeaId(object),
                })
                .unwrap();
        }
        let view = Neighborhood::for_idea(&graph, IdeaId(3)).unwrap();
        assert_eq!(view.parents, BTreeSet::from([IdeaId(1), IdeaId(2)]));
        assert_eq!(view.children, BTreeSet::from([IdeaId(4)]));
        assert_eq!(
            view.overlays,
            [Link {
                subject: IdeaId(1),
                relation: Contradicts,
                object: IdeaId(3)
            }]
        );
        assert_eq!(Neighborhood::for_idea(&graph, IdeaId(6)), None);
    }
}
pub mod api;
