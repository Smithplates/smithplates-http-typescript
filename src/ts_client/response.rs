use super::{Operation, UNIT, Value, View, capitalize, literal, name, target};
use smithplates_http_core::http_validate::Response;
use std::collections::BTreeMap;

const PROBLEM: &str = "smithplates.codegen.http#httpProblem";

pub(super) struct Variant {
    pub ty: String,
    pub parser: Option<String>,
    pub status: u64,
    pub media_type: String,
    pub headers: String,
    pub static_headers: String,
}

crate::expose!(Variant {
    ty,
    status,
    media_type,
    headers,
    static_headers
});

fn pairs<'a>(items: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let entries = items
        .into_iter()
        .map(|(left, right)| format!("[{}, {}]", literal(left), literal(right)))
        .collect::<Vec<_>>();
    format!("[{}]", entries.join(", "))
}

fn static_headers(response: &Response<'_>, payload: Option<&Value>) -> String {
    let mut headers = BTreeMap::new();
    if response.problem.is_some()
        || payload.is_some_and(|shape| !shape["traits"][PROBLEM].is_null())
    {
        headers.insert("Content-Type", "application/problem+json");
    }
    let explicit = match payload {
        Some(shape) => {
            let header = &shape["traits"]["smithplates.codegen.http#httpStaticHeader"];
            header["name"].as_str().zip(header["value"].as_str())
        }
        None => response.static_header,
    };
    if let Some((key, value)) = explicit {
        headers.insert(key, value);
    }
    pairs(headers)
}

fn payload_type(v: &View<'_>, id: &str) -> Result<String, String> {
    let shape = v.shape(id);
    Ok(match shape["type"].as_str() {
        Some("list") => format!("List[{}]", payload_type(v, target(&shape["member"])?)?),
        Some("map") => format!(
            "Map[String, {}]",
            payload_type(v, target(&shape["value"])?)?
        ),
        Some("structure" | "union" | "enum" | "intEnum") | None => name(id).into(),
        Some(kind) => capitalize(kind),
    })
}

fn variant(
    v: &View<'_>,
    response: &Response<'_>,
    error: bool,
    websocket: bool,
) -> Result<Variant, String> {
    let id = response.id;
    let status = response.status.into();
    if id == UNIT {
        return Ok(Variant {
            ty: "__empty__".into(),
            parser: None,
            status,
            media_type: "null".into(),
            headers: "[]".into(),
            static_headers: "[]".into(),
        });
    }
    let headers: Vec<_> = response.headers().map(|m| (m.key, m.wire)).collect();
    let payload = response.payload().filter(|_| !websocket);
    let blob = payload.filter(|m| !error && m.kind == "blob");
    let media_type = if !headers.is_empty() && headers.len() == response.members.len() {
        "null".into()
    } else if let Some(blob) = blob {
        literal(blob.media_type.unwrap_or("application/octet-stream"))
    } else {
        literal("application/json")
    };
    // Only a sole explicit payload without headers replaces the success wrapper.
    let payload = payload.filter(|_| headers.is_empty()).map(|m| m.target);
    let static_shape = payload.filter(|_| blob.is_none()).map(|id| v.shape(id));
    let (model, ty) = match payload {
        Some(target) if !error => (target, payload_type(v, target)?),
        _ => (id, name(id).to_owned()),
    };
    Ok(Variant {
        ty,
        parser: blob.is_none().then(|| model.into()),
        status,
        media_type,
        headers: pairs(headers),
        static_headers: static_headers(response, static_shape),
    })
}

pub(super) fn variants(v: &View<'_>, op: &Operation<'_>) -> Result<Vec<Variant>, String> {
    let mut variants = vec![variant(v, &op.response, false, op.websocket)?];
    for error in op.errors() {
        variants.push(variant(v, error, true, false)?);
    }
    Ok(variants)
}
