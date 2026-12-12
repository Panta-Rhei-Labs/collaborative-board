# Repository skills

The [agent contract](agent-contract/SKILL.md) belongs to Collaborative Board. The other two directories contain Markdown from [supabase/agent-skills](https://github.com/supabase/agent-skills/tree/c9be0e931b7930f7d02126d04774d904c381e7d7/skills), revision `c9be0e931b7930f7d02126d04774d904c381e7d7`, under the [upstream MIT license](LICENSE.supabase).

| Skill | Upstream path | Version |
|---|---|---|
| [Supabase](supabase/SKILL.md) | `skills/supabase` | 0.1.2 |
| [Postgres best practices](supabase-postgres-best-practices/SKILL.md) | `skills/supabase-postgres-best-practices` | 1.1.1 |

The only local adjustment removes a trailing space from line 30 of `supabase-postgres-best-practices/references/_contributing.md`.

To update, compare both directories and the root license at a specific upstream commit in a temporary checkout. Review the diff for new scripts, links and instructions. Copy only the reviewed directories and license. Update this revision and the versions together. No global installation is required.
