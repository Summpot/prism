use bytes::Bytes;
use tokio_util::codec::LengthDelimitedCodec;

use super::types::{
    CONTROL_PROTO_V1, ControlError, ControlMsg, Envelope, HelloRejectReason,
    MAX_CONTROL_FRAME_BYTES,
};

pub fn length_codec() -> LengthDelimitedCodec {
    LengthDelimitedCodec::builder()
        .length_field_length(4)
        .max_frame_length(MAX_CONTROL_FRAME_BYTES)
        .new_codec()
}

pub fn encode_msg(msg: &ControlMsg) -> Result<Bytes, ControlError> {
    encode_envelope(&Envelope {
        proto: CONTROL_PROTO_V1,
        msg: postcard::to_allocvec(msg)?,
    })
}

pub fn encode_envelope(env: &Envelope) -> Result<Bytes, ControlError> {
    let bytes = postcard::to_allocvec(env)?;
    if bytes.len() > MAX_CONTROL_FRAME_BYTES {
        return Err(ControlError::FrameTooLarge);
    }
    Ok(Bytes::from(bytes))
}

pub fn decode_envelope(buf: &[u8]) -> Result<Envelope, ControlError> {
    if buf.len() > MAX_CONTROL_FRAME_BYTES {
        return Err(ControlError::FrameTooLarge);
    }
    Ok(postcard::from_bytes(buf)?)
}

pub fn decode_msg(env: &Envelope) -> Result<ControlMsg, ControlError> {
    if env.proto != CONTROL_PROTO_V1 {
        return Err(ControlError::UnsupportedVersion(env.proto));
    }
    Ok(postcard::from_bytes(&env.msg)?)
}

#[cfg(test)]
pub fn decode_frame(buf: &[u8]) -> Result<ControlMsg, ControlError> {
    decode_msg(&decode_envelope(buf)?)
}

pub fn reject_unsupported_version(peer: u16) -> Result<Bytes, ControlError> {
    encode_msg(&ControlMsg::HelloReject {
        reason: HelloRejectReason::UnsupportedVersion {
            peer,
            server: CONTROL_PROTO_V1,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::control::types::{Envelope, FEATURE_RPC};

    #[test]
    fn envelope_roundtrip() {
        let msg = ControlMsg::Hello {
            features: FEATURE_RPC,
        };
        let bytes = encode_msg(&msg).unwrap();
        let got = decode_frame(&bytes).unwrap();
        assert_eq!(got, msg);
    }

    #[test]
    fn dynamic_middleware_survives_postcard_and_http() {
        use crate::prism::control::{ControlMethod, ControlPayload, MiddlewareItem};
        use crate::prism::middleware::{
            ConfigFieldSchema, ConfigFieldType, MiddlewareConfigSchema,
        };
        use serde_json::json;
        let config = std::collections::HashMap::from([
            ("enabled".into(), json!(true)),
            ("level".into(), json!(3)),
            ("names".into(), json!(["a", "b"])),
            ("text".into(), json!("123")),
        ]);
        let item = MiddlewareItem {
            name: "example".into(),
            schema: Some(MiddlewareConfigSchema {
                name: "example".into(),
                fields: vec![ConfigFieldSchema {
                    key: "level".into(),
                    label: "Level".into(),
                    description: String::new(),
                    field_type: ConfigFieldType::U8,
                    default_value: json!(2),
                }],
            }),
            effective_config: config.clone(),
        };
        let http = serde_json::to_value(&item).unwrap();
        assert_eq!(http["effective_config"]["enabled"], true);
        assert_eq!(http["schema"]["fields"][0]["default_value"], 2);
        for msg in [
            ControlMsg::Request {
                id: 1,
                method: ControlMethod::PutMiddlewareConfig {
                    name: "example".into(),
                    config: config.clone(),
                },
            },
            ControlMsg::Response {
                id: 2,
                result: Ok(ControlPayload::Middlewares(vec![item])),
            },
            ControlMsg::Response {
                id: 3,
                result: Ok(ControlPayload::MiddlewareConfig(config.clone())),
            },
            ControlMsg::Response {
                id: 4,
                result: Ok(ControlPayload::MiddlewareConfigUpdated {
                    status: "ok".into(),
                    name: "example".into(),
                    config,
                }),
            },
        ] {
            assert_eq!(decode_frame(&encode_msg(&msg).unwrap()).unwrap(), msg);
        }
    }

    #[test]
    fn legacy_empty_middleware_config_keeps_its_v1_encoding() {
        use crate::prism::control::ControlMethod;
        let method = ControlMethod::PutMiddlewareConfig {
            name: "x".into(),
            config: Default::default(),
        };
        let bytes = [18, 1, b'x', 0];
        assert_eq!(postcard::to_allocvec(&method).unwrap(), bytes);
        assert_eq!(
            postcard::from_bytes::<ControlMethod>(&bytes).unwrap(),
            method
        );
        assert!(postcard::from_bytes::<ControlMethod>(&[18, 1, b'x', 1, b'{']).is_err());
    }

    #[test]
    fn unknown_proto_is_unsupported() {
        let env = Envelope {
            proto: 99,
            msg: vec![1, 2, 3],
        };
        let bytes = encode_envelope(&env).unwrap();
        let decoded = decode_envelope(&bytes).unwrap();
        let err = decode_msg(&decoded).unwrap_err();
        match err {
            ControlError::UnsupportedVersion(99) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}
