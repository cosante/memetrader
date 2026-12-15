---
name: parabolic-chapter
description: Run a builder chapter (e.g. a Superteam chapter) on Parabolic, or join one. Use when the user asks about the chapter leaderboard, joining a chapter, endorsing a member, Launch Friday, or how their chapter's builders' launches are doing.
---

# Parabolic chapters

A chapter is a builder community. Its record is public and comes from chain history: how many of its members' launches stayed clean (never exited the lock before vesting ended). Chapters are ranked by the Wilson 95% lower bound of that clean rate, so a long clean record beats one lucky launch.

Chapters are registered by the Parabolic operator with the chapter lead's wallet. Everything after that is signed by the wallet it concerns. Signing a message moves no money and sends no transaction.

## Everyone

- `parabolic_chapters`: the leaderboard (members, endorsed members, launches, early exits, fees to devs, paid to holders, chapter pool).
- `parabolic_chapter` with a slug: members with their signed join and endorsement, and Launch Friday picks.

## Builders

- `parabolic_join_chapter` with the slug. One chapter per wallet; joining another moves you and clears your endorsement. Your launches then count for that chapter.
- An endorsement from the chapter lead plus a verified builder record shows as `chapter_endorsed` on your badge (`parabolic_badge`).

## Chapter leads (the local wallet must be the registered lead)

- `parabolic_endorse_member` with the member's wallet.
- Launch Friday: one curated slot per chapter per week. Find a member's announced launch with `parabolic_scheduled_launches` (it must be planned on that Friday, UTC), then `parabolic_pick_launch_friday` with the slug, the Friday's date and the schedule id. A member announces with `parabolic_schedule_launch`.
- Alerts for the chapter's members go to a Telegram chat or Discord webhook with the filter `chapter:<slug>` (operator runs `parabolic-alerts subscribe`).

Before any signature, say what is signed and that it moves no money; sign only after a yes.
