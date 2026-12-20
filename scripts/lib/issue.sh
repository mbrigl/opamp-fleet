# shellcheck shell=bash
# The plain forms of a command that opens an issue on its own (NUC-template-learns-from-projects
# §4), read one way by the rule docs/opens-no-issue of scripts/check-docs.sh and the rule
# github/opens-no-issue of the GitHub adapter's check, each over its own files. The header of
# scripts/check-docs.sh says what each form matches and what the reading misses.

# issue_openers <file...> — each command of the files that opens an issue, one line
# '<file><TAB><line><TAB><reason>' each. A command is a line and the lines its trailing
# backslashes join to it, named by its first line; a line whose first non-space character is '#'
# starts no command. The first form a command matches is its reason: cli, api, graphql, http, or
# script.
issue_openers() {
  (($#)) || return 0
  awk '
    function word(w) { return "(^|[^[:alnum:]_-])" w "([^[:alnum:]_-]|$)" }
    function form(c) {
      if (c ~ word("gh[[:space:]]+issue[[:space:]]+(create|new)")) return "cli"
      if (c ~ word("gh[[:space:]]+api") && c ~ path && c !~ get && (c ~ post || c ~ field)) return "api"
      if (c ~ /(^|[^[:alnum:]_])createIssue[[:space:]]*[(]/) return "graphql"
      if (c ~ word("(curl|wget)") && c ~ path && (c ~ post || c ~ data)) return "http"
      if (c ~ /(^|[^[:alnum:]_])issues\.create[[:space:]]*[(]/ || c ~ /uses:[[:space:]]*[^[:space:]]*create-(an-)?issue/) return "script"
      return ""
    }
    BEGIN {
      path = "repos/[^[:space:]]*/issues([[:space:]\"\047`]|$)"
      get = "(-X|--method|--request)[[:space:]=]*GET"
      post = "(-X|--method|--request)[[:space:]=]*POST"
      field = "[[:space:]](-f|-F|--field|--raw-field|--input)([[:space:]=]|$)"
      data = "[[:space:]](-d|--data[a-z-]*|--json|--post-data|--post-file)([[:space:]=]|$)"
    }
    FNR == 1 { cmd = "" }
    {
      if (cmd == "") { if ($0 ~ /^[[:space:]]*#/) next; at = FNR }
      if (/\\$/) { cmd = cmd substr($0, 1, length($0) - 1) " "; next }
      c = cmd $0; cmd = ""
      r = form(c)
      if (r != "") printf "%s\t%s\t%s\n", FILENAME, at, r
    }
  ' "$@"
}
