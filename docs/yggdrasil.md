# Yggdrasil tunnels

Prism can run a Yggdrasil node inside the service or desktop process. It uses a
userspace IPv6 TCP stack and the same Yamux framing, service registration and
authentication as the normal TCP tunnel. It can carry both TCP and UDP services.
It creates no TUN device, host routes, multicast discovery service or Yggdrasil
admin socket.

## Run a pair on one machine

Use separate work directories for the two processes. Each needs a different
identity. The following example publishes a local service on port 25565 through
an edge listener on 127.0.0.1 port 25566. Set the same private Prism token on
both sides.

Save the following as `edge.toml`.

```toml
[tunnel]
auth_token = "replace-with-a-shared-token"

[tunnel.yggdrasil]
listen = ["tcp://127.0.0.1:9001"]

[[tunnel.endpoints]]
transport = "yggdrasil"
listen_addr = ":7000"
```

Start the server with `prism --config edge.toml --workdir ./edge-data`. Copy the
IPv6 address from the `Yggdrasil node started` log entry. If the environment
filters out informational logs, set `RUST_LOG=info` for this run. In PowerShell,
run `$env:RUST_LOG = "info"` in the shell used to start Prism. Use the address in place of
`201:abcd::1234` below. Keep the brackets.

Save the following as `connector.toml`.

```toml
[tunnel]
auth_token = "replace-with-a-shared-token"

[tunnel.yggdrasil]
peers = ["tcp://127.0.0.1:9001"]

[tunnel.connector]
transport = "yggdrasil"
server_addr = "[201:abcd::1234]:7000"

[[tunnel.services]]
name = "local-game"
proto = "tcp"
local_addr = "127.0.0.1:25565"
remote_addr = "127.0.0.1:25566"
```

Start `prism --config connector.toml --workdir ./connector-data`. Once it
registers, connect to `127.0.0.1:25566` on the server. To test with a third
node, give both endpoints a `peers` entry for the same reachable Yggdrasil router.
The connector still dials the edge node's IPv6 address.

| Setting | Where it listens or connects |
| --- | --- |
| `tunnel.yggdrasil.listen` and `peers` | Real Yggdrasil links. Port 9001 is a host TCP port in this example. Use reachable peer URIs when running on different machines. |
| `tunnel.endpoints[].listen_addr` | Virtual TCP port 7000 on the edge node. Use `:7000`, `[::]:7000` or the node's own bracketed IPv6 address with a port. |
| `tunnel.connector.server_addr` or `tunnel.client.server_addr` | Destination node IPv6 and virtual port. `yggdrasil://[201:abcd::1234]:7000` also works with `transport = "auto"`. |
| `tunnel.services[].local_addr` and `remote_addr` | Ordinary service sockets on the connector and edge hosts. |

## Node settings

All tunnel roles and endpoints in one Prism process share the node configured
under `[tunnel.yggdrasil]`. Supply at least one `peers` or `listen` entry.
Prism starts a node only when this section is present. Restart Prism after
changing its settings. Automatic discovery never selects or publishes a
Yggdrasil endpoint. Explicit Yggdrasil targets require a node address in
`200::/8` and a nonzero port. They bypass DNS and fallback. Peer URIs may use
hostnames, which the link layer resolves separately.

- `private_key_path` defaults to `yggdrasil.key` under the work directory. A missing
  file is created once in Ed25519 PKCS#8 PEM format. Keep it private and back it
  up to retain the address. Prism refuses to replace an unreadable or invalid key.
- `allowed_public_keys` accepts a list of 64-digit hexadecimal public keys for
  direct peer links. The default empty list allows any peer to establish a link.
- `group_password` limits end-to-end Yggdrasil sessions to nodes using the same
  password. Prism's tunnel token or authentication provider still controls
  tunnel access. Treat peer query parameters and this password as credentials.

When peering with a Go node, omit the per-link `?password=` option. The current
Rust and Go implementations encode nonempty peering passwords differently.
You can pin the peer's public key with `?key=` on an outbound link.

For a container, persist the work directory and publish only the host ports
needed for peering and the services. A virtual endpoint needs no Docker port
mapping.

## Desktop

Put `yggdrasil.toml` next to `desktop_ui.json` in the [desktop configuration
directory](desktop.md). Use just the node settings in that file.

```toml
peers = ["tcp://127.0.0.1:9001"]
private_key_path = "desktop.key"
```

Select **Yggdrasil** and enter the edge address with brackets and a port, or
paste a `yggdrasil://` address. The latency check uses the embedded stack as
well. The desktop shares the node between probes and the active connection,
then releases it after its last user disconnects. A shared `prism://` link
carries the transport and destination. Configure peering and identity locally
on each desktop.
