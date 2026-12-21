//! A stand-in `op` that keeps a vault: items made by `item create` (from arguments, or from a
//! template on standard input when the call names nothing but its vault, as the operator item's
//! secrets must be given), changed by `item edit`, listed, read, injected and deleted as the
//! calls of the 1Password store use them. It refuses what the real `op` would misread: a
//! template on the standard input of an edit, or of a create that names more than its vault, an
//! option it does not know (`--url`), a field without a type. Every call leaves its arguments,
//! its standard input and its file descriptor 3 in `argv.N`, `stdin.N` and `fd3.N`.

pub const VAULT_OP: &str = r##"#!/bin/sh
d=${0%/*}
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" >"$d/count"
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv.$n"
cat >"$d/stdin.$n"
v=$d/vault
mkdir -p "$v"
tab=$(printf '\t')

fail() { printf '[ERROR] %s\n' "$1" >&2; exit 1; }
escape() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
by_title() {
  for dir in "$v"/*/; do
    [ -f "$dir/title" ] && [ "$(cat "$dir/title")" = "$1" ] && { printf '%s' "${dir%/}"; return 0; }
  done
  return 1
}
# The item an edit or a delete names, by id or by title as the real `op` takes it.
find_item() {
  if [ -f "$v/$1/title" ]; then printf '%s' "$v/$1"; else by_title "$1"; fi
}
bump() { echo $(($(cat "$1/version") + 1)) >"$1/version"; }

# Fills the item in $1 from the template of a create: its title, its category and its fields,
# which are all hidden ones, one value to a label.
from_template() {
  tpl=$d/stdin.$n
  [ "$(grep -o '"type":"CONCEALED"' "$tpl" | wc -l)" = "$(grep -o '"label":"' "$tpl" | wc -l)" ] || fail "a field has no type"
  grep -o '"title":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$1/title"
  grep -o '"category":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$1/category"
  grep -o '"label":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$d/labels.$n"
  grep -o '"value":"[^"]*"' "$tpl" | cut -d'"' -f4 >"$d/values.$n"
  i=0
  while IFS= read -r label; do
    i=$((i + 1))
    printf '\t%s\t%s\n' "$label" "$(sed -n "${i}p" "$d/values.$n")"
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
    *) section=; label=$name ;;
  esac
  touch "$1/fields"
  : >"$1/fields.new"
  while IFS="$tab" read -r s l val; do
    [ "$s" = "$section" ] && [ "$l" = "$label" ] || printf '%s\t%s\t%s\n' "$s" "$l" "$val" >>"$1/fields.new"
  done <"$1/fields"
  [ $mode = set ] && printf '%s\t%s\t%s\n' "$section" "$label" "$value" >>"$1/fields.new"
  mv "$1/fields.new" "$1/fields"
}

show() {
  printf '{"id":"%s","title":"%s","version":%s,"category":"%s","tags":["%s"],"fields":[' \
    "$(basename "$1")" "$(cat "$1/title")" "$(cat "$1/version")" "$(cat "$1/category")" "$(cat "$1/tags")"
  sep=
  while IFS="$tab" read -r s l val; do
    printf '%s{"id":"f","type":"STRING","label":"%s","value":"%s","section":{"id":"s","label":"%s"}}' \
      "$sep" "$l" "$(escape "$val")" "$s"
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
      category=$(tr 'a-z ' 'A-Z_' <"$dir/category")
      printf '%s{"id":"%s","title":"%s","category":"%s","tags":["%s"]}' \
        "$sep" "$(basename "$dir")" "$(cat "$dir/title")" "$category" "$(cat "$dir/tags")"
      sep=,
    done
    printf ']\n' ;;
  "item get")
    if [ "$3" = - ]; then
      for id in $(grep -o '"id":"[^"]*"' "$d/stdin.$n" | cut -d'"' -f4); do
        show "$v/$id"
      done
    else
      dir=$(by_title "$3") || fail "\"$3\" isn't an item in the \"$want_vault\" vault"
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
        --vault|--format|--ssh-generate-key) shift 2 ;;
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
