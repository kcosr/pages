# Security

## Reporting a problem

Contact the repository owner privately. Use **Report a vulnerability** in GitHub’s Security tab when available. Include the affected version or Git commit, the expected behavior and a minimal example using fictional data. Keep credentials, share URLs, private documents, database exports, tenant details and unredacted logs out of issues and pull requests.

## Running Pages

- Keep management and published content on [separate origins](docs/operators/installation.md#https-and-the-reverse-proxy). Use the local HTTP configuration only on loopback. Keep the health listener private.
- Treat uploaded HTML as executable content. Check the [viewer restrictions](docs/reference/viewer.md), inspect changes before preview and limit agent activation to trusted locations.
- Use separate PostgreSQL roles for [migration and runtime](docs/operators/postgres.md). Keep connection files, keys and encrypted backups out of the checkout.
- Follow the [incident response instructions](docs/operators/installation.md#recover-access-or-respond-to-exposure) if an account, link or package is exposed.

The [release checks](docs/release.md#security-and-privacy-review) cover dependencies and isolated test installations. Validate proxy configuration, access controls, backup recovery and any [Microsoft tenant integration](docs/operators/entra.md) in the intended environment.
