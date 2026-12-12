//! Establish and recover the client side of the persistent control channel.

use std::sync::Arc;

use super::{Client, ControlChannel, LOG_TARGET, control_token};
use crate::prism::control::{
    self, ControlErrorCode, ControlMethod, ControlPayload, ControlRpcError,
};
use crate::prism::tunnel::protocol;

impl Client {
    /// Opens an in-band control stream targeting the server's `$control` service.
    pub async fn open_control_stream(
        &self,
    ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
        let sess = self
            .connection
            .read()
            .await
            .session()
            .ok_or_else(|| anyhow::anyhow!("tunnel client: not connected to server"))?;

        let mut stream = sess.open_stream().await?;
        protocol::write_proxy_stream_header_with_flags(
            &mut stream,
            protocol::ProxyStreamKind::Tcp,
            protocol::CONTROL_SERVICE_NAME,
            protocol::FLAG_RAW,
        )
        .await?;

        Ok(stream)
    }

    /// Get the live channel or open one on the current transport session.
    pub async fn ensure_control_channel(&self) -> Result<Arc<ControlChannel>, ControlRpcError> {
        // Concurrent reconnects share one handshake. Normal RPCs only hold this
        // lock to clone the channel, never while waiting for a method response.
        let mut slot = self.control.lock().await;
        if let Some(channel) = slot.as_ref()
            && !channel.is_closed()
        {
            return Ok(channel.clone());
        }
        if !self.is_connected().await {
            return Err(ControlRpcError::unavailable(
                "tunnel client: not connected to server",
            ));
        }

        *slot = None;
        let stream = self.open_control_stream().await.map_err(|err| {
            tracing::warn!(target: LOG_TARGET, err = %err, "tunnel client: failed to open $control stream");
            ControlRpcError::unavailable(format!("failed to open $control stream: {err}"))
        })?;
        let channel = control::connect(stream, control::client_features()).await.map_err(|err| {
            tracing::warn!(target: LOG_TARGET, err = %err, "tunnel client: $control handshake failed");
            ControlRpcError::unavailable(format!("$control handshake failed: {err}"))
        })?;
        tracing::info!(target: LOG_TARGET,
            features = channel.features(),
            "tunnel client: $control control channel ready"
        );

        if let Some(token) = control_token(&self.config.auth_token) {
            let auth = ControlMethod::Authenticate {
                token: token.to_owned(),
            };
            match channel.call(auth).await {
                Ok(_) => {
                    tracing::info!(target: LOG_TARGET, "tunnel client: $control authenticated on connect")
                }
                Err(err) => {
                    tracing::debug!(target: LOG_TARGET, err = %err, "tunnel client: $control initial authenticate returned error")
                }
            }
        }
        *slot = Some(channel.clone());
        Ok(channel)
    }

    /// Active `$control` control channel, if the current tunnel session finished handshake.
    pub async fn control_channel(&self) -> Option<Arc<ControlChannel>> {
        self.ensure_control_channel().await.ok()
    }

    /// Retry once on a closed channel, sharing the replacement with other callers.
    pub async fn control_rpc(
        &self,
        method: ControlMethod,
    ) -> Result<ControlPayload, ControlRpcError> {
        let channel = self.ensure_control_channel().await?;
        match channel.call(method.clone()).await {
            Err(err)
                if err.code == ControlErrorCode::Unavailable && err.message.contains("closed") =>
            {
                tracing::debug!(target: LOG_TARGET, "$control channel closed during RPC; attempting transparent re-establishment");
                self.ensure_control_channel().await?.call(method).await
            }
            result => result,
        }
    }
}

#[cfg(test)]
mod tests;
