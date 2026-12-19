#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
# The parts of a night's generated programs (differential-random.yml, #7)
# that no runner took, told apart from the parts that ran and did not pass
# (#119). GitHub cancels a job no runner took after about 15 minutes: its
# conclusion is `cancelled` and it has no steps. A job that ran has steps,
# whatever it came to (a difference, a timeout, a build error, the job's own
# limit).
#
#   differential-rerun.sh report <run>
#       What each part of the run's attempt came to, for the run's summary
#       (the attempt is $GITHUB_RUN_ATTEMPT, or the run's latest). Reads only.
#       Writes `finished`, `ran_failed` and `file_before` to $GITHUB_OUTPUT:
#       how many parts finished on this attempt, how many of those ran and
#       did not pass, and what the job that files a difference came to on
#       the attempt before (`none` on the first).
#   differential-rerun.sh rerun <run>
#       Asks GitHub to run again the parts no runner took, each part at most
#       twice a run. A part that ran and did not pass is never run again by
#       this, and neither is a run that the schedule or a person did not start.
#       DRY_RUN=1 says what it would ask and asks nothing.
#
# A run cannot do this for itself: while any of its jobs is in progress the
# API answers 403, "This workflow is already running". `rerun` is for
# differential-random-rerun.yml, which starts when the run has ended, and it
# acts only on a run that has ended in `failure`: a run somebody cancelled
# ends in `cancelled`, and its queued jobs have no steps either.
#
# One request runs again either one job or every job that did not pass. So:
#   - every part that did not pass is one no runner took for the first time:
#     one request, `rerun-failed-jobs`, and they all run again together;
#   - a part that is not to run again stands beside them: one request for
#     one job, and the next part follows when that attempt has ended (the
#     workflow starts again then), so the part that ran is left as it is.
# A part is run again at most twice: while the times it was cancelled with
# no steps, over all the run's attempts, number two or fewer (no runner took
# 13 of 56 macOS parts over fourteen nights, and a part run again once was
# twice not taken again). That also ends the chain.
#
# Needs gh, jq, GH_TOKEN and GH_REPO (owner/name). The token needs
# `actions: read` for `report` and `actions: write` for `rerun`.
set -euo pipefail
# A failed `gh api` inside $( ) stops the script too.
shopt -s inherit_errexit

WORKFLOW=.github/workflows/differential-random.yml
# How a part's job name starts in that workflow, and the name of the job that
# files a difference. The two have to agree with it.
PARTS_NAME='random programs, on '
FILE_NAME='file what differed'
# How many times a part no runner took is run again, at most.
MOST=2

die() { echo "::error::$*" >&2; exit 1; }

mode=${1:-}
RUN=${2:-}
case "$mode" in report | rerun) ;; *) die "usage: differential-rerun.sh report|rerun <run>" ;; esac
case "$RUN" in '' | *[!0-9]*) die "the run is not a number: '$RUN'" ;; esac
[ -n "${GH_REPO:-}" ] || die "GH_REPO is not set"

# Lines for the reader: to the log, and to the run's summary page.
tell() { tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"; }
say() { printf '%s\n' "$@" | tell; }

api() { gh api -H "Accept: application/vnd.github+json" "$@"; }

run=$(api "repos/$GH_REPO/actions/runs/$RUN")
path=$(jq -r '.path' <<<"$run")
[ "$path" = "$WORKFLOW" ] || die "run $RUN is of $path, not of $WORKFLOW"
url=$(jq -r '.html_url' <<<"$run")
attempt=$(jq -r '.run_attempt' <<<"$run")
if [ "$mode" = report ]; then attempt=${GITHUB_RUN_ATTEMPT:-$attempt}; fi
case "$attempt" in '' | *[!0-9]*) die "the attempt is not a number: '$attempt'" ;; esac

if [ "$mode" = rerun ]; then
  status=$(jq -r '.status' <<<"$run")
  conclusion=$(jq -r '.conclusion' <<<"$run")
  event=$(jq -r '.event' <<<"$run")
  say "### Generated programs: [run $RUN]($url), attempt $attempt" ""
  case "$event" in
    schedule | workflow_dispatch) ;;
    *)
      say "Nothing asked: the run was started by \`$event\`. Only a run the schedule or a person started is looked at."
      exit 0
      ;;
  esac
  if [ "$status" != completed ]; then
    say "Nothing asked: the run is \`$status\`, and a run that has not ended cannot be run again."
    exit 0
  fi
  if [ "$conclusion" != failure ]; then
    say "Nothing asked: the run ended in \`$conclusion\`. Only a run that ended in \`failure\` is looked at (a run somebody cancelled ends in \`cancelled\`)."
    exit 0
  fi
fi

started=$(api "repos/$GH_REPO/actions/runs/$RUN/attempts/$attempt" --jq '.run_started_at')

# Every attempt's jobs. An attempt lists every job of the run: one that was
# not run again is listed with a new id and the times of its first run, so a
# job finished on this attempt when it ended after the attempt began.
jobs=$(
  for a in $(seq 1 "$attempt"); do
    api --paginate "repos/$GH_REPO/actions/runs/$RUN/attempts/$a/jobs?per_page=100" --jq '.jobs[]' \
      | jq -c --argjson a "$a" '. + {listed_in: $a}'
  done
)

plan=$(jq -s --arg name "$PARTS_NAME" --arg file "$FILE_NAME" --arg started "$started" --argjson attempt "$attempt" --argjson most "$MOST" '
  def never_taken: .conclusion == "cancelled" and ((.steps // []) | length) == 0;
  def again: .kind == "never-taken" and .times <= $most;
  def no_runner: "no runner took it (cancelled after \(.waited) minutes with no steps)";
  def nth: (["first", "second", "third"][.times - 1] // "\(.times)th") + " time";

  # What the job that files a difference came to on the attempt before.
  (map(select(.listed_in == $attempt - 1 and (.name | startswith($file)))) | .[0].conclusion // "none") as $file_before
  | map(select(.name | startswith($name))) as $all
  # How many times no runner took a part: a job listed again under a later
  # attempt has the same end, and counts once.
  | ($all | map(select(never_taken)) | group_by(.name)
     | map({key: .[0].name, value: (map(.completed_at) | unique | length)}) | from_entries) as $times
  | ($all | map(select(.listed_in == $attempt - 1 and never_taken) | .name)) as $before
  | ($all | map(select(.listed_in == $attempt)) | map({
        id, conclusion,
        label: (.name | ltrimstr($name) | sub(" \\(#[0-9]+\\)$"; "")),
        kind: (if .conclusion == "success" then "passed"
               elif .conclusion == null then "unfinished"
               elif never_taken then "never-taken"
               else "ran-and-failed" end),
        now: (.completed_at != null and .completed_at >= $started),
        waited: (if .started_at and .completed_at
                 then (((.completed_at | fromdate) - (.started_at | fromdate)) / 60 | round) else "?" end),
        times: ($times[.name] // 0),
        before: (.name as $n | $before | index($n) != null)
      }) | sort_by(.label)) as $parts
  | ($parts | map(select(again))) as $again
  | ($parts | map(select(.kind != "passed" and (again | not)))) as $stands
  | {
      total: ($parts | length),
      passed: ($parts | map(select(.kind == "passed")) | length),
      finished: ($parts | map(select(.now)) | length),
      ran_failed: ($parts | map(select(.now and .kind == "ran-and-failed")) | length),
      file_before: $file_before,
      ask: (if ($again | length) == 0 then "nothing" elif ($stands | length) == 0 then "together" else "one" end),
      job: ($again[0].id // null),
      report: [
        ($parts[] | select(.now and .before and .kind == "passed")
          | "- **\(.label)** was run again on this attempt, because no runner took it on the one before: it passed."),
        ($parts[] | select(.kind == "ran-and-failed")
          | "- **\(.label)** ran and did not pass (`\(.conclusion)`)"
            + (if .now and .before then ". It was run again on this attempt, because no runner took it on the one before."
               elif .now then "." else ", on an earlier attempt." end)),
        ($parts[] | select(.kind == "never-taken")
          | "- **\(.label)**: \(no_runner), for the \(nth)" + (if .times <= $most
              then ". Its programs were not compared. differential-random-rerun.yml runs it again when this run has ended in `failure`."
              else ". Its programs were not compared, and it is not run again." end)),
        ($parts[] | select(.kind == "unfinished") | "- **\(.label)** has no conclusion yet.")
      ],
      rerun: [
        ($parts[] | select(.kind == "ran-and-failed")
          | "- **\(.label)** ran and did not pass (`\(.conclusion)`): not run again. A part that ran is never run again by this."),
        ($parts[] | select(.kind == "never-taken" and .times > $most)
          | "- **\(.label)**: \(no_runner), for the \(nth): not run again."),
        ($parts[] | select(.kind == "unfinished") | "- **\(.label)** has no conclusion: not run again."),
        ($again | to_entries[] | .key as $i | .value
          | "- **\(.label)**: \(no_runner): " + (if $i == 0 or ($stands | length) == 0 then "run again."
              else "waits, and follows when the attempt this starts has ended." end))
      ]
    }' <<<"$jobs")

total=$(jq -r '.total' <<<"$plan")
[ "$total" -gt 0 ] || die "no job of run $RUN is named '$PARTS_NAME...': the name in $WORKFLOW and the one in this script have parted"

if [ "$mode" = report ]; then
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    jq -r '"finished=\(.finished)", "ran_failed=\(.ran_failed)", "file_before=\(.file_before)"' <<<"$plan" >> "$GITHUB_OUTPUT"
  fi
  say "### The night's parts, attempt $attempt: $(jq -r '.passed' <<<"$plan") of $total passed" ""
  if [ "$attempt" -gt 1 ]; then
    say "$(jq -r '.finished' <<<"$plan") of the $total finished on this attempt; the others stand as an earlier attempt left them." ""
  fi
  jq -r '.report[]' <<<"$plan" | tell
  exit 0
fi

jq -r '.rerun[]' <<<"$plan" | tell
case "$(jq -r '.ask' <<<"$plan")" in
  nothing)
    say "" "Nothing asked: no part of this attempt is one no runner took for the first time."
    exit 0
    ;;
  together)
    say "" "Every part that did not pass is one no runner took, so they run again together (\`rerun-failed-jobs\`), and the job that files a difference with them."
    request=(-X POST "repos/$GH_REPO/actions/runs/$RUN/rerun-failed-jobs")
    ;;
  one)
    job=$(jq -r '.job' <<<"$plan")
    say "" "A part that is not to run again stands beside them, so one part is run again an attempt (job $job), and the job that files a difference with it."
    request=(-X POST "repos/$GH_REPO/actions/jobs/$job/rerun")
    ;;
  *) die "no plan for run $RUN" ;;
esac

if [ "${DRY_RUN:-}" = 1 ]; then
  say "" "DRY_RUN=1, nothing asked. It would be: \`gh api ${request[*]}\`"
  exit 0
fi
api --silent "${request[@]}" -F enable_debug_logging=false
say "" "Asked: attempt $((attempt + 1)) of [run $RUN]($url)."
