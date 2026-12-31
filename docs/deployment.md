# Deployment

One container for the app, plus one per bank connector that needs a browser. All state is in the
`/data` volume: `picsou.db` and `.secrets/`, which holds the key that decrypts it. BoursoBank, CIC,
CMES, DEGIRO, Natixis and Sofidy run inside the app and need no container.

## Update

```sh
make deploy
```

It puts the current commit live on this machine, under rootless Podman quadlets. It checks and builds at the
same time, rebuilds and restarts only what changed, saves the database (the last ten are in
`~/.local/share/picsou-backups`), and puts everything back if a new container does not answer. Going back to an
older state on purpose is a `git revert`, then `make deploy`.

It reads `~/.config/containers/systemd/`: `balthazar.container` for the app, `picsou-<name>.container` for each
connector you use, built from `services/<name>-auth`. Each says `Image=localhost/<unit>:live`, and the app keeps
its data in the `picsou_data` volume.

With Compose: `git pull && docker compose -f docker/docker-compose.yml up -d --build`. Migrations run when the
app starts, and there is no way back to an older version except a backup.

## Back up

Stop the app, copy the whole volume, start it again. Never copy `picsou.db` from a running app: SQLite
keeps recent writes in `picsou.db-wal`. A database without its `.secrets/` cannot be read.

## Logs

Each request gets an id, sent back in the `x-request-id` header and written on every line logged under it, the
background work it starts included. `LOGGING_FORMAT=json` writes one JSON object per line, for a log collector.

## HTTPS

Enable Banking refuses a plain HTTP callback, and installing the app on a phone needs HTTPS too. Set
it up before the first launch: the wizard stores the address you open it on (otherwise correct the
callback URL, the allowed origins and secure cookies in the admin page).

- **Caddy, included.** Add `tls` to `COMPOSE_PROFILES` and set `PICSOU_DOMAIN`. A public name gets a
  Let's Encrypt certificate. A LAN address or `.local` name gets one from Caddy's own authority, whose
  root each device must trust: `docker compose -f docker/docker-compose.yml cp
  proxy:/data/caddy/pki/authorities/local/root.crt .`
- **Your own proxy.** Forward to port 8080 with `X-Forwarded-Proto` and `X-Forwarded-Host`, and set
  `PICSOU_PROXY_IP` to its address as the app sees it: only that peer is believed about the client's
  address. WebSocket upgrades must pass (remote sign-in to Revolut).

Port 8080 stays open in plain HTTP. Close it at the firewall once HTTPS works.
