//! A stand-in `op` that keeps a vault: items made by `item create` (from arguments, or from a
//! template on standard input when the call names nothing but its vault, as the operator item's
//! secrets must be given), changed by `item edit`, listed, read, injected and deleted as the
//! calls of the 1Password store use them. It refuses what the real `op` would misread: a
//! template on the standard input of an edit, or of a create that names more than its vault, an
//! option it does not know (`--url`), a field without a type. Every call leaves its arguments,
//! its standard input and its file descriptor 3 in `argv.N`, `stdin.N` and `fd3.N`.

pub const VAULT_OP: &str = r##"#!/bin/sh
d=${0%/*}
# The shell builtins `read` and the parameter expansions stand in for `cat`, `basename` and the
# like wherever a call would start many processes: a call that reads every item was 150 ms.
n=0
[ ! -f "$d/count" ] || read -r n <"$d/count"
n=$((n + 1))
echo "$n" >"$d/count"
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv.$n"
cat >"$d/stdin.$n"
v=$d/vault
[ -d "$v" ] || mkdir -p "$v"
tab=$(printf '\t')
nl='
'

fail() { printf '[ERROR] %s\n' "$1" >&2; exit 1; }
escape() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
# Reads the first line of the file $1 into the variable $2, empty when the file is.
first() { eval "$2="; IFS= read -r "$2" <"$1" || true; }
by_title() {
  for dir in "$v"/*/; do
    [ -f "$dir/title" ] || continue
    first "$dir/title" found
    [ "$found" = "$1" ] && { printf '%s' "${dir%/}"; return 0; }
  done
  return 1
}
# The item a get, an edit or a delete names, by id or by title as the real `op` takes it.
find_item() {
  if [ -f "$v/$1/title" ]; then printf '%s' "$v/$1"; else by_title "$1"; fi
}
bump() { first "$1/version" version; echo $((version + 1)) >"$1/version"; }

# Fills the item in $1 from the template of a create: its title, its category and its fields,
# which are all hidden ones or text, one value to a label.
from_template() {
  tpl=$d/stdin.$n
  [ "$(grep -o '"type":"\(CONCEALED\|STRING\)"' "$tpl" | wc -l)" = "$(grep -o '"label":"' "$tpl" | wc -l)" ] || fail "a field has no type"
  grep -o '"title":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$1/title"
  grep -o '"category":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$1/category"
  grep -o '"label":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$d/labels.$n"
  grep -o '"value":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$d/values.$n"
  i=0
  while IFS= read -r label; do
    i=$((i + 1))
    printf -- '-\t%s\t%s\n' "$label" "$(sed -n "${i}p" "$d/values.$n")"
  done <"$d/labels.$n" >"$1/fields"
}

# Sets or deletes one field of the item in $1 as the assignment $2 says.
assign() {
  name=${2%%=*}
  value=${2#*=}
  case $name in
    state\[file\])
      [ "$value" = /dev/fd/3 ] || fail "the file of state is not at /dev/fd/3"
      cat /dev/fd/3 >"$1/state" || fail "cannot read /dev/fd/3"
      cp "$1/state" "$d/fd3.$n"
      # A vault that keeps another attachment than it was given, for the read-back.
      [ -f "$d/corrupt-state" ] && printf ' ' >>"$1/state"
      return ;;
    *\[delete\]) name=${name%\[delete\]}; value= ; mode=delete ;;
    *\[text\]) name=${name%\[text\]}; mode=set ;;
    URL) mode=url ;;
    *) fail "the field $name has no type" ;;
  esac
  case $mode in url) echo "$value" >"$1/url"; return ;; esac
  case $name in
    *.*) section=${name%%.*}; label=${name#*.} ;;
    *) section=-; label=$name ;;
  esac
  [ -f "$1/fields" ] || : >"$1/fields"
  kept=
  while IFS="$tab" read -r s l val; do
    [ "$s" = "$section" ] && [ "$l" = "$label" ] || kept=$kept$s$tab$l$tab$val$nl
  done <"$1/fields"
  [ $mode = set ] && kept=$kept$section$tab$label$tab$value$nl
  printf '%s' "$kept" >"$1/fields"
}

show() {
  first "$1/title" title; first "$1/version" version; first "$1/category" category; first "$1/tags" tags
  printf '{"id":"%s","title":"%s","version":%s,"category":"%s","tags":["%s"],"fields":[' \
    "${1##*/}" "$title" "$version" "$category" "$tags"
  sep=
  while IFS="$tab" read -r s l val; do
    [ "$s" = - ] && s=
    case $val in *[\\\"]*) val=$(escape "$val") ;; esac
    printf '%s{"id":"f","type":"STRING","label":"%s","value":"%s","section":{"id":"s","label":"%s"}}' \
      "$sep" "$l" "$val" "$s"
    sep=,
  done <"$1/fields"
  printf '],"files":[]}\n'
}

# The vault every call names; `vault-name` beside the stand-in changes it from `drydock`.
want_vault=$(cat "$d/vault-name" 2>/dev/null || echo drydock)
given=; prev=
for a in "$@"; do [ "$prev" = --vault ] && given=$a; prev=$a; done
case "$1 $2" in
  "item get"|"inject ") ;;
  *) [ "$given" = "$want_vault" ] || fail "\"$given\" isn't a vault in this account" ;;
esac

case "$1 $2" in
  "item list")
    [ -f "$d/no-vault" ] && fail "\"$want_vault\" isn't a vault in this account"
    printf '['
    sep=
    for dir in "$v"/*/; do
      [ -f "$dir/title" ] || continue
      first "$dir/title" title; first "$dir/category" category; first "$dir/tags" tags
      category=$(printf '%s' "$category" | tr 'a-z ' 'A-Z_')
      id=${dir%/}
      printf '%s{"id":"%s","title":"%s","category":"%s","tags":["%s"]}' \
        "$sep" "${id##*/}" "$title" "$category" "$tags"
      sep=,
    done
    printf ']\n' ;;
  "item get")
    if [ "$3" = - ]; then
      for id in $(grep -o '"id":"[^"]*"' "$d/stdin.$n" | cut -d'"' -f4); do
        show "$v/$id"
      done
    else
      dir=$(find_item "$3") || fail "\"$3\" isn't an item in the \"$want_vault\" vault"
      show "$dir"
    fi ;;
  "item create")
    template=
    if [ -s "$d/stdin.$n" ]; then
      [ $# -eq 4 ] || fail "item create read a template from standard input"
      template=yes
    fi
    shift 2
    dir=$v/i$n; mkdir -p "$dir"; : >"$dir/fields"; : >"$dir/tags"; echo 1 >"$dir/version"
    [ -z "$template" ] || from_template "$dir"
    while [ $# -gt 0 ]; do
      case $1 in
        --category) echo "$2" >"$dir/category"; shift 2 ;;
        --title) echo "$2" >"$dir/title"; shift 2 ;;
        --tags) echo "$2" >"$dir/tags"; shift 2 ;;
        # A pair of its own for each item: the private half is a word to look for in what is said.
        --ssh-generate-key)
          printf -- '-\tprivate key\tprivate-half-of-i%s\n-\tpublic key\tssh-ed25519 AAAAmade%s\n' "$n" "$n" >"$dir/fields"
          shift 2 ;;
        --vault|--format) shift 2 ;;
        --*) fail "unknown option $1" ;;
        *) assign "$dir" "$1"; shift ;;
      esac
    done
    show "$dir" ;;
  "item edit")
    [ -s "$d/stdin.$n" ] && fail "item edit read a template from standard input"
    title=$3; shift 3
    dir=$(find_item "$title") || fail "\"$title\" isn't an item"
    while [ $# -gt 0 ]; do
      case $1 in
        --vault) shift 2 ;;
        --*) fail "unknown option $1" ;;
        *) assign "$dir" "$1"; shift ;;
      esac
    done
    bump "$dir" ;;
  "item delete")
    dir=$(find_item "$3") || fail "\"$3\" isn't an item in the \"drydock\" vault"
    rm -r "$dir" ;;
  "inject ")
    [ -f "$d/inject-nothing" ] && exit 0
    # The real `op inject` leaves control bytes out of what it prints (a template that began
    # its files with 0x1e got them back without it), whichever way they came in.
    while IFS= read -r line; do
      case $line in
        "{{ op://"*" }}")
          ref=${line#"{{ op://"}; ref=${ref% \}\}}
          [ "${ref%%/*}" = "$want_vault" ] || fail "\"${ref%%/*}\" isn't a vault in this account"
          id=$(printf '%s' "$ref" | cut -d/ -f2); field=$(printf '%s' "$ref" | cut -d/ -f3)
          [ -f "$v/$id/$field" ] || fail "\"$field\" isn't a field of $id"
          cat "$v/$id/$field"; printf '\n' ;;
        *) printf '%s\n' "$line" ;;
      esac
    done <"$d/stdin.$n" >"$d/injected.$n"
    tr -d '\000-\010\013-\037' <"$d/injected.$n" ;;
  *) fail "the stand-in vault does not know: $*" ;;
esac
"##;
