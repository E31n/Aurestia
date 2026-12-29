# Security policy

**Keep suspected vulnerabilities private.** If you are unsure whether a bug could expose someone’s data or put their device or server at risk, use the private route first. This includes problems with the player, plugins, web client, self-hosted relay, installers and updates.

## Report a vulnerability

Try [GitHub’s private vulnerability report form](https://github.com/E31n/Aurestia/security/advisories/new). Confirm that GitHub offers a private report for **E31n/Aurestia** before entering any details.

### If the private form is unavailable

Ask a maintainer for a private channel. You can use the [setup or usage question form](https://github.com/E31n/Aurestia/issues/new?template=support_question.yml) and select **Request a private channel**. That request is public. Choose **Not applicable** for the platform, leave optional fields blank and use only the following text.

**Title** — Request for a private channel

**Message** — Could a maintainer provide a private channel for a security report?

Wait for a maintainer to confirm a private channel before sharing anything further. Keep all details out of public issues, comments, pull requests, branches and commit messages. Even a component name, version or screenshot can give the problem away.

## What to include in private

- The Aurestia version or commit, where you obtained the build and the affected platform. For a self-hosted setup, describe the relevant configuration with placeholders.
- What you expected, what happened and who could be affected. Mention any permissions or settings the issue depends on.
- The shortest steps you already have to demonstrate the issue using your own test data. Include a small redacted excerpt if it helps explain the result.

Never send passwords, tokens, signing keys, private media, full logs or profile backups. Replace real addresses, usernames and local paths with placeholders, even in private. If a credential was exposed, revoke or rotate it at the service that issued it.

Please coordinate the timing of any public write-up or fix with the maintainers through the private channel.

## Versions and ordinary bugs

Include the affected version even if you are using an older build. During alpha, please do not assume that older builds will receive backports. If you already know whether a newer build is affected, include that information too.

For ordinary playback, setup or interface problems without a security impact, use the [issue forms](https://github.com/E31n/Aurestia/issues/new/choose). Remove personal information and private media before submitting.
