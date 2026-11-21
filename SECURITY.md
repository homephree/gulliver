# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub: **Security → Report a vulnerability**
on this repository. Do not open a public issue for a security problem.

Include the Gulliver version (`gulliver --version`), what you ran, and what happened. You can
expect an acknowledgement within a week.

## Supported versions

Only the latest release receives fixes.

## What is in scope

Gulliver reads schema and model files, runs SPARQL queries over them, and can serve a rendered
view on `localhost` (`--serve`) or act as an MCP server over stdio (`gulliver mcp`). Of
particular interest: a crafted model or schema file that causes code execution, file writes
outside what the command names, or unbounded resource use.
