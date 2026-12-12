//! Shared DNS JSON wire format. Each caller decides how to handle status,
//! fallback and missing records.

use serde::Deserialize;

#[derive(Clone, Copy)]
pub(super) struct RecordType {
    pub(super) name: &'static str,
    code: u16,
}

pub(super) const TXT: RecordType = RecordType {
    name: "TXT",
    code: 16,
};
pub(super) const SVCB: RecordType = RecordType {
    name: "SVCB",
    code: 64,
};
pub(super) const HTTPS: RecordType = RecordType {
    name: "HTTPS",
    code: 65,
};

impl RecordType {
    pub(super) fn url(self, endpoint: &str, domain: &str) -> String {
        format!("{endpoint}?name={domain}&type={}", self.name)
    }

    pub(super) fn request(
        self,
        client: &reqwest::Client,
        endpoint: &str,
        domain: &str,
    ) -> reqwest::RequestBuilder {
        client
            .get(self.url(endpoint, domain))
            .header("Accept", "application/dns-json, application/json")
            .header("User-Agent", "prism/0.1.0")
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct Response {
    #[serde(rename = "Status", alias = "status")]
    pub(super) status: Option<i32>,
    #[serde(rename = "Answer", alias = "answer", default)]
    answer: Vec<Answer>,
}

#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(rename = "type", alias = "Type")]
    record_type: Option<u16>,
    #[serde(rename = "data", alias = "Data")]
    data: String,
}

impl Response {
    pub(super) fn values(self, kind: RecordType) -> impl Iterator<Item = String> {
        self.answer
            .into_iter()
            .filter(move |answer| answer.record_type.is_none_or(|code| code == kind.code))
            .map(|answer| answer.data)
    }
}
