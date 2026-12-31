use super::{Operation, literal};

pub(super) struct Scheme {
    pub id: String,
    pub location: String,
    pub name: String,
    pub prefix: String,
}

crate::expose!(Scheme {
    id,
    location,
    name,
    prefix
});

// Every operation in this view shares one service catalog. The registry and
// all route groups must agree on the constructor, even for a public group.
pub(super) fn configured(ops: &[&Operation<'_>]) -> bool {
    ops.first().is_some_and(|op| !op.auth.schemes.is_empty())
}

pub(super) fn schemes(ops: &[&Operation<'_>]) -> Vec<Scheme> {
    ops.first()
        .into_iter()
        .flat_map(|op| op.auth.schemes.iter())
        .map(|s| Scheme {
            id: s.id.into(),
            location: s.location.into(),
            name: literal(s.name),
            prefix: s.prefix.map(literal).unwrap_or_else(|| "null".into()),
        })
        .collect()
}

pub(super) struct Auth {
    pub alternatives: Vec<String>,
    pub anonymous: bool,
}

crate::expose!(Auth {
    alternatives,
    anonymous
});

impl Auth {
    pub fn new(op: &Operation<'_>) -> Self {
        let mut alternatives: Vec<_> = op.auth.active.iter().map(|s| literal(s.id)).collect();
        let anonymous = alternatives.is_empty() || op.auth.optional;
        if anonymous {
            alternatives.push(literal("smithy.api#noAuth"));
        }
        Self {
            alternatives,
            anonymous,
        }
    }
}
