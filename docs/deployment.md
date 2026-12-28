# Deployment

One container for the app, plus one per bank connector that needs a browser. All state is in the
`/data` volume: `picsou.db` and `.secrets/`, which holds the key that decrypts it. BoursoBank, CIC,
CMES, DEGIRO, Natixis and Sofidy run inside the app and need no container.

## Update

```sh
docker compose -f docker/docker-compose.yml pull && docker compose -f docker/docker-compose.yml up -d
```

`PICSOU_TAG` in `docker/.env` pins a version. Migrations run when the app starts, and there is no way
back to an older version except a backup. Under Podman quadlets, change the tag of each `Image=`
line, then `systemctl --user daemon-reload` and restart the units.

## Back up

Stop the app, copy the whole volume, start it again. Never copy `picsou.db` from a running app: SQLite
keeps recent writes in `picsou.db-wal`. A database without its `.secrets/` cannot be read.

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
  address. WebSocket upgrades must pass (remote sign-in to Revolut and Amex).

Port 8080 stays open in plain HTTP. Close it at the firewall once HTTPS works.

## Release

`make release VERSION=x.y.z`, from a clean and up-to-date `main`, runs the checks, dates the
`[Unreleased]` notes of `CHANGELOG.md`, commits, tags and pushes. The tag starts the only GitHub
workflow (`.github/workflows/release.yml`), which publishes the images, for x86-64 only.
