# Release checklist

## Before making a repository public

- [ ] Choose which history to publish. For a fresh start, keep the development repository
  private and publish a reviewed source snapshot to a new repository. Check that its owner
  and name match the links in the app, pack catalog, updater and website.
- [ ] If reusing the development repository, inventory **all** branches and tags with
  `git ls-remote --heads --tags origin`. Replacing `main` leaves commits reachable through
  other refs, including the pack tags. Review pull requests, issues, Actions logs, artifacts
  and release assets separately. GitHub may retain pull request refs and cached views.
  [GitHub's guidance on sensitive data](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository)
  explains the limits of rewriting history.
- [ ] Scan the publication snapshot and release files for credentials and private data. Review
  example documents, screenshots, reports and paths by hand. Revoke or rotate any exposed key
  before publishing. Keep private signing keys and backups outside the repository.
- [ ] Check the license and attribution for each bundled dependency and pack source. Keep any
  uncertain material out of public releases until permission to redistribute is documented.
  **Textbooks Full** needs particular attention. Its LibreTexts sources describe some pages
  without a license and others with educational-use restrictions. Check the actual pages,
  remove any that lack permission and rebuild affected packs and catalog entries. A missing
  license label alone does not grant permission to redistribute.
- [ ] Protect the default branch and release tags. Check Actions permissions and who may
  create a release. Configure the signing secrets only in the repository used for releases.
  After publication enable [private vulnerability reporting](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/configure-vulnerability-reporting/configure-for-a-repository)
  and verify the reporting path in [SECURITY.md](../SECURITY.md) from a contributor account.
- [ ] Publish approved pack releases from the reviewed history with the exact catalog tags and
  file names, using `--latest=false`. After publication, check signed-out downloads against the catalog.
  Keep copies of the assets and checksums while moving them. A source snapshot alone does
  not include release assets.
- [ ] Publish the first app release and confirm GitHub marks it **Latest**. Check that
  `releases/latest` points to the app version and that the installer links and
  `releases/latest/download/latest.json` work. Repeat signed out once the repository is public.

## Before each app release

- [ ] Follow [CONTRIBUTING.md](../CONTRIBUTING.md#checks) from a clean checkout. Check
  `cargo audit` and `npm audit` in their respective project folders. Review maintenance
  warnings as well as security advisories.
- [ ] Run the manual Release workflow. Try the app and CLI on macOS, Windows and Linux with a
  temporary `ALMANAC_HOME`. Install the `almanac` command from Settings, then run `almanac doctor`
  in a new terminal. Load a model, import a PDF in the app and the CLI, install a
  pack and check offline search. Test the command approvals shown on each platform.
- [ ] Compare the displayed model results with their dated reports. Record the number of
  cases, repeats, skipped checks, model files and hardware for new performance claims.
- [ ] Follow [the release steps](../CONTRIBUTING.md#releasing). Review the draft and verify
  checksums, notices and the signed update on each platform before publishing.
- [ ] From a signed-out session, check the website downloads, the latest app release and
  `latest.json`. Confirm that publishing a pack did not move the app's latest release.
