use super::{Import, Operation, UNIT, View, literal, name, target};
use smithplates_http_core::http_validate::{Binding, Member as HttpMember};

pub(super) struct Member {
    name: String,
    pub param: String,
    pub ty: String,
    pub required: bool,
    pub wire: String,
    pub list: bool,
    model: Option<String>,
    structured: bool,
}

crate::expose!(Member { param, ty, required, wire, list } computed { indent: Text });

fn model_id<'a>(v: &'a View<'_>, mut id: &'a str) -> Result<Option<&'a str>, String> {
    let mut visited = Vec::new();
    loop {
        if visited.contains(&id) {
            return Err(format!("Recursive collection in HTTP member: {id}"));
        }
        visited.push(id);
        let shape = v.shape(id);
        match shape["type"].as_str() {
            Some("map") => id = target(&shape["value"])?,
            Some("list" | "set") => id = target(&shape["member"])?,
            Some("structure" | "union" | "enum" | "intEnum") if id != UNIT => return Ok(Some(id)),
            _ => return Ok(None),
        }
    }
}

impl Member {
    pub fn indent(&self) -> &'static str {
        if self.required { "" } else { "  " }
    }

    fn new(v: &View<'_>, member: &HttpMember<'_>) -> Result<Self, String> {
        let id = member.target;
        let model = model_id(v, id)?;
        let traits = &member.field["traits"];
        let ty = if id == UNIT {
            "null".into()
        } else if member.kind == "timestamp" && !traits["smithy.api#timestampFormat"].is_null() {
            if traits["smithy.api#timestampFormat"] == "epoch-seconds" {
                "number".into()
            } else {
                "string".into()
            }
        } else {
            v.strategy.render_type(v.model, id, false)
        };
        Ok(Self {
            name: member.key.into(),
            param: v.strategy.member(member.key),
            ty,
            required: member.required,
            wire: literal(member.wire),
            list: member.kind == "list",
            model: model.map(str::to_owned),
            structured: model == Some(id),
        })
    }

    fn parameter(&self) -> String {
        let optional = if self.required { "" } else { " | null" };
        format!("{}: {}{optional}", self.param, self.ty)
    }

    fn data(&self) -> String {
        if self.structured {
            format!("dumpApiModel({})", self.param)
        } else {
            self.param.clone()
        }
    }
}

pub(super) struct Document {
    pub id: String,
    param: String,
    wrapper: String,
}

pub(super) struct Request {
    pub headers: Vec<Member>,
    pub labels: Vec<Member>,
    pub queries: Vec<Member>,
    pub body: Vec<Member>,
    pub document: Option<Document>,
    pub path: String,
    pub content_type: bool,
}

crate::expose!(Request { headers, queries, path, content_type } computed { params: TextList });

impl Request {
    pub fn new(v: &View<'_>, op: &Operation<'_>) -> Result<Self, String> {
        let input = op.request.id;
        let mut path = op.uri.to_owned();
        let mut headers = Vec::new();
        let mut labels = Vec::new();
        let mut greedy_label = None;
        let mut queries = Vec::new();
        let mut body = Vec::new();
        let mut content_type = false;
        let mut nested = None;
        for binding in op.request.ordered() {
            let member = Member::new(v, binding)?;
            match binding.binding {
                Binding::Label { greedy, .. } => {
                    let key = binding.key;
                    let param = &member.param;
                    if greedy {
                        path = path.replace(
                            &format!("{{{key}+}}"),
                            &format!(
                                "${{String({param}).split(\"/\").map(encodeRfc3986).join(\"/\")}}"
                            ),
                        );
                        greedy_label = Some(member);
                    } else {
                        path = path.replace(
                            &format!("{{{key}}}"),
                            &format!("${{encodeRfc3986(String({param}))}}"),
                        );
                        labels.push(member);
                    }
                }
                Binding::Query => queries.push(member),
                Binding::Other(id) => return Err(format!("unsupported @{id} binding")),
                Binding::Header => {
                    content_type |= binding.wire.eq_ignore_ascii_case("content-type");
                    headers.push(member);
                }
                Binding::Payload | Binding::Document => {
                    if binding.nested {
                        nested = Some((binding.key, binding.target));
                    }
                    body.push(member);
                }
            }
        }
        // Existing TypeScript signatures put the greedy label after all other
        // labels, even when it appears earlier in the URI.
        labels.extend(greedy_label);
        let has_route = !headers.is_empty() || !labels.is_empty() || !queries.is_empty();
        let document = if !has_route
            && !op.request.blob()
            && (!body.is_empty() || (op.websocket && input != UNIT))
        {
            let (field, id) = nested
                .filter(|_| body.len() == 1)
                .unwrap_or((name(input), input));
            Some(Document {
                id: id.into(),
                param: v.strategy.member(field),
                wrapper: input.into(),
            })
        } else {
            None
        };
        Ok(Self {
            headers,
            labels,
            queries,
            body,
            document,
            path,
            content_type,
        })
    }

    pub fn imports(&self, v: &View<'_>) -> Vec<Import> {
        let mut imports = Vec::new();
        if let Some(doc) = &self.document {
            imports.push(Import::model(v, &doc.wrapper));
        }
        for member in self.route().chain(&self.body) {
            if let Some(id) = &member.model {
                imports.push(Import::model(v, id));
            }
        }
        imports
    }

    pub fn message_imports(&self, v: &View<'_>) -> impl Iterator<Item = Import> {
        self.body
            .iter()
            .filter_map(|m| m.model.as_deref())
            .map(|id| Import::model(v, id))
    }

    fn route(&self) -> impl Iterator<Item = &Member> {
        self.headers.iter().chain(&self.labels).chain(&self.queries)
    }

    pub fn params(&self) -> Vec<String> {
        let mut params: Vec<_> = self.route().map(Member::parameter).collect();
        if let Some(doc) = &self.document {
            params.push(format!("{}: {}", doc.param, name(&doc.id)));
        } else {
            params.extend(self.body.iter().map(Member::parameter));
        }
        params
    }

    pub fn body_expression(&self) -> Option<String> {
        if let Some(doc) = &self.document {
            return Some(format!("dumpApiModel({})", doc.param));
        }
        match self.body.as_slice() {
            [] => None,
            [member] => Some(member.data()),
            members => {
                let entries = members
                    .iter()
                    .map(|m| format!("{}: {}", literal(&m.name), m.data()))
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(format!("{{ {entries} }}"))
            }
        }
    }
}
