#!/bin/sh
# A stand-in for `gh api`. It prints what the real one does, and sends nothing outside this computer.
set -eu
[ "$1" = api ] && shift
input= method=GET
while [ $# -gt 1 ]; do
  case "$1" in
    --include) shift ;;
    --hostname) domain=$2; shift 2 ;;
    --header) set -- "$@" -H "$2"; shift 2 ;;
    --method) method=$2; shift 2 ;;
    --input) input=yes; shift 2 ;;
    -H) break ;;
    *) path=$1; shift ;;
  esac
done
case "$domain" in
  signed-out.example) echo "To get started with GitHub CLI, please run:  gh auth login" >&2; exit 4 ;;
  offline.example) echo "error connecting to $domain" >&2; exit 1 ;;
esac
[ -z "$input" ] || set -- "$@" --data-binary @- --request "$method"
curl --silent --noproxy '*' --include "$@" "http://$domain/$path"
exit 1
