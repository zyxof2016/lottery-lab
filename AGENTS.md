# Repository Guidelines

## Project Structure

The `lottery-lab` workspace starts with this guide. As source code, tests, and assets are added, document their locations and the main entry points in the root README. Follow the layout established there when adding modules or fixtures.

## Build, Test, and Local Development

Build, test, and run commands are pending the first implementation. When a change introduces one of these workflows, add the exact command, required tool versions, and working directory to the README. Once Git is initialized, use `git status --short` to review the files in your change and `git diff --check` to catch whitespace errors.

## Coding Style and Testing

Follow the indentation and naming conventions of nearby files. Use the repository's formatter and linter once configured, and keep formatting changes focused on the files you edit. Name tests for the behavior they verify and follow the test runner's file naming convention once established. For behavior changes, run the relevant tests and record the command and result. When introducing a test runner, document how to run an individual test and the full suite.

## Commits and Pull Requests

Use short, imperative commit subjects such as `Document local setup`. Once the project has Git history, check `git log -10 --format=%s` for established conventions. In pull requests, explain what changed and why, summarize the checks you ran, and link the relevant issue when available. Include screenshots for visible interface changes.

## Release

Complete each requested code change by testing, committing, pushing to GitHub, and deploying to the production server. Stage the intended files and run `./deploy/release.sh "Update ticket forms"` from the repository root. The script runs the checks, pushes `main`, installs the release on the existing SSH target, and verifies the HTTPS entry point.
