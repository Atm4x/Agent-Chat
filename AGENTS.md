# Agent Chat: engineering rules

## Full replacements and legacy cleanup

- When a new implementation fully replaces an existing feature, remove the superseded implementation in the same change. Do not retain it for backward compatibility, as a fallback mode, preview toggle, deprecated API, parallel UI, or an unused code path.
- Remove associated obsolete configuration flags, compatibility adapters, dead helpers, tests of removed behavior, and stale documentation. Update all callers, schemas and instructions to the single current implementation.
- Verify functional parity at the actual user entry points, including edge cases and performance. If the replacement does not yet cover required behavior, finish it rather than silently retaining two implementations. Preserve user data and necessary security checks; do not mistake active infrastructure (such as bounded internal loading or data migration) for obsolete feature code.
- Work only in the existing project checkout. Do not create Git worktrees or copies of the project in other directories.
