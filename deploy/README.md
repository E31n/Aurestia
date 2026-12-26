# Host Aurestia in a browser

**The relay has no login.** Anyone who can reach it can open the app, request art and send requests to every music server you name. Keep it on your computer or behind a private network or access check. Keep login enabled on the music server too.

## Start on this computer

Use Docker with Compose and a checkout with the web app. The image uses the built files in `apps/web/dist/` if present. Otherwise it needs the Trunk page at `apps/web/index.html` and builds it for you. Start in the project root.

```sh
cd deploy
docker compose up --build --wait
curl -fsS http://127.0.0.1:7700/health
```

Open <http://localhost:7700/>. The first build can take a while. Only this computer can reach the published port. The container runs without root, with a read-only filesystem and no music folder. Stop it with `docker compose down`.

## Connect your Navidrome

If the browser can reach Navidrome directly, create a file called `.env` beside the Compose file with this line. Replace the example address with your server's HTTPS address.

```dotenv
AURESTIA_SERVER=https://navidrome.example.org
```

If the browser cannot connect, give the server a name instead. The relay must be able to reach it from inside the container. For example, if both containers share a Docker network and the other service is named `navidrome`, use the following line.

```dotenv
AURESTIA_SERVER=music=http://navidrome:4533
```

Run `docker compose up --wait` again. The page starts with `/proxy/server/music` in the second case. Sign in to Navidrome in the app. Never put a password, token or private link in this file. Inside the relay container, `localhost` points back to the relay. Only use HTTP for a trusted connection on a private network.

## Open it on another device

Use HTTPS. A browser needs a [secure connection for its private file store](https://developer.mozilla.org/en-US/docs/Web/API/FileSystemSyncAccessHandle) and [to install the app](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable). Browsers make an exception for localhost. An ordinary HTTP address on your home network does not get that exception.

1. Point your domain at the machine running Compose. Leave port 7700 on localhost.
2. Run [Caddy](Caddyfile) or [nginx](nginx.conf) on that machine. Replace the example name and the example network with your domain and the range of addresses allowed to connect, such as your VPN. Use the examples only when clients connect directly to this reverse proxy. A load balancer in front changes which address it sees.
3. Caddy can get a certificate for a reachable domain. For nginx, set the paths to your certificate and key. Serve the app at the root of the domain. Keep the response headers intact.
4. Open the HTTPS address. Check that a device outside your allowed network cannot open it.

HTTPS protects traffic to the proxy. It does not decide who may use the site. Keep request URLs out of logs on every hop. The Caddy example disables HTTP error logging globally for a dedicated instance. The nginx example disables access and error logs for this site. The relay counts requests by the address it connects to directly, so visitors behind one reverse proxy share the art limit.

## Settings

The program also runs on its own with `aurestia-relay --listen 127.0.0.1:7700 --web-dir apps/web/dist`. Use `0.0.0.0:7700` only when you intend to listen on every IPv4 interface. Restart after changing the web files or settings.

| Command option | Environment variable | Effect |
| --- | --- | --- |
| `--listen` | `AURESTIA_LISTEN` | Defaults to `127.0.0.1:7700`. The container listens on all interfaces inside Docker. |
| `--web-dir` | `AURESTIA_WEB_DIR` | Trusted web files including `index.html`. The container uses `/srv/web`. |
| `--local-files` | `AURESTIA_LOCAL_FILES=on` | Off by default. Visitors may choose a folder on their own device. The relay cannot read it. |
| `--server` | `AURESTIA_SERVER` | A direct address or `name=address`. The first entry is the starting server. Each named entry enables a proxy route. |
| `--art-host` | `AURESTIA_ART_HOST` | Add an exact public DNS name for pictures. |
| `--zerochan-user` | `AURESTIA_ZEROCHAN_USER` | Optional username sent to Zerochan for all visitors. |

Repeat server and art options or separate environment entries with commas or newlines. Command options replace the matching environment list. The [security notes](../apps/relay/README.md) describe which data passes through the relay.
