# Local release-feed verification

The ignored Rust test uses the production release client with a loopback Postman simulation and a Caddy HTTPS reverse proxy. It checks newer and current versions, malformed release metadata, HTTP 503, and HTTP 302. The test trusts the isolated Caddy CA for its own requests.

From the repository root, run the simulation in one PowerShell terminal.

```powershell
postman simulation run postman/simulations/motp-release-feed.sim.yaml --port 42571 --no-history --output ndjson
```

In a second terminal, serve it over HTTPS with Caddy.

```powershell
$area = New-Item -ItemType Directory -Force -Path .analysis/update-simulation
$storage = (Join-Path $area.FullName 'caddy-storage').Replace('\', '/')
$config = Join-Path $area.FullName Caddyfile
@"
{
    admin off
    persist_config off
    skip_install_trust
    auto_https disable_redirects
    storage file_system "$storage"
}
https://127.0.0.1:42572 {
    bind 127.0.0.1
    tls internal
    reverse_proxy 127.0.0.1:42571
}
"@ | Set-Content -LiteralPath $config
caddy run --config $config --adapter caddyfile
```

Once both are listening, run the Rust test from a third terminal.

```powershell
$env:MOTP_TEST_RELEASE_BASE = 'https://127.0.0.1:42572/releases'
$env:MOTP_TEST_RELEASE_CA = (Resolve-Path .analysis/update-simulation/caddy-storage/pki/authorities/local/root.crt).Path
cargo test --locked --manifest-path rust/app/Cargo.toml --lib updates::tests::checks_postman_release_responses_over_https -- --ignored --exact
```

Stop both local services with Ctrl+C after the run.
