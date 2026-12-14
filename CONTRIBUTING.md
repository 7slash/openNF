# Contributing to openNF

Bug fixes, documentation corrections and focused improvements are welcome. You can submit a small, self-contained fix directly.

For a major feature, redesign or broad refactor, please open an issue before writing the code. Describe the problem, who would benefit and the smallest change that would solve it. Wait for maintainer feedback on the scope before investing substantial time.

The maintainer makes the final decision on each pull request. A change may be declined if it falls outside the project’s goals or adds more complexity than the project can maintain. Early discussion helps establish a direction, but it does not guarantee a merge.

## Reporting a bug

Use the [bug report template](.github/ISSUE_TEMPLATE/bug_report.md). Include the openNF version or commit, operating system, what you expected and steps to reproduce the problem. For scanning issues, include the source type, file format and scan settings.

Use sample files and remove private paths from logs and screenshots. Keep real catalogs, cached previews and CSV exports out of public reports.

For a suspected security vulnerability, use **Security → Advisories → Report a vulnerability** on GitHub when available. Keep sensitive details out of public issues and pull requests.

## Submitting a pull request

- Keep the change focused on one problem. Explain what changed, why and how you tested it. Link the related issue if there is one.
- For bug fixes, add a regression test when practical. Run the [development checks](docs/development.md#tests) relevant to your change and note any platforms or checks you could not test.
- Discuss new dependencies or third-party assets first so the maintainer can review their licensing and maintenance requirements. See the [project license](LICENSE) and [third-party notices](THIRD_PARTY.md).
