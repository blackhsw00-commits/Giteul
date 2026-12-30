#!/bin/sh
# 사용법: validate.sh 파일.bcf 스키마폴더
file=$(realpath "$1"); xsd=$(realpath "$2"); tmp=$(mktemp -d)
unzip -q "$file" -d "$tmp" || exit 1
fail=0
for f in $(find "$tmp" -type f ! -name '*.png'); do
  case "$f" in
    */bcf.version) s=version.xsd;; *.bcfv) s=visinfo.xsd;; */markup.bcf) s=markup.xsd;;
    */extensions.xml) s=extensions.xsd;; */documents.xml) s=documents.xsd;; *) continue;;
  esac
  xmllint --noout --schema "$xsd/$s" "$f" >/dev/null 2>"$tmp.err" || { fail=1; head -5 "$tmp.err"; }
done
[ $fail = 0 ] && echo "OK $1" || echo "FAIL $1"
rm -rf "$tmp" "$tmp.err"
exit $fail
