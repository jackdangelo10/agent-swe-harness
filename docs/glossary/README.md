# Glossary

Knowledge memory: a durable, human-facing record of domain concepts learned while building
this project. The counterpart to the concept registry (`ai_workspace/registry/concepts.toml`,
which is code memory for agents) — this is for people.

## Why it exists

When the agent has to go learn something external to do the work — a library's model, a
math idea, a domain term the user did not know — that understanding is usually thrown away
the moment the task ends, and re-researched next time. The glossary keeps it.

This is a **convention, not a gate** (tier `advisory` in the rule set): the agent is
encouraged to offer a glossary entry after it fetches external context, but nothing blocks
on a missing one.

## Layout

Split by topic; one short Markdown file per concept.

```
docs/glossary/
  python/
    generators.md
  machine-learning/
    attention.md
  linear-algebra/
    eigenvectors.md
```

## Entry shape

Keep entries concise and in the user's own learning voice — a few paragraphs, plus a link
or two to the source that was consulted. A good entry answers: what is it, why it mattered
here, and the one thing that was non-obvious.

```markdown
# Eigenvectors

What: a vector whose direction is unchanged by a given linear map, only scaled.
Why here: used to find the stable axes of the physics solver in src/sim/.
Non-obvious: the eigenvalue can be negative, which flips the vector.

Source: <link>
```

If you would rather keep this record private, gitignore `docs/glossary/`; it is committed
by default so a team shares what it learns.
