# Implementation and review record

Base commit `550f0cec4e94` records the approved design. Each milestone is identified by its Git branch. For its exact revision run `git rev-parse pages/01-foundation` with the applicable branch name. Each branch starts at the preceding tip. Work on independent modules is concurrent in one checkout, with one shared contract. Integration checks are retained for the final build.

| Step | Scope and local evidence | Additional checks |
| --- | --- | --- |
| 01 | Locked Rust dependencies and CLI, strict configuration, React shell, generated operation schema, annotated browser sign-in and guide checks | Repeat embedded help and guide checks on the live service |
