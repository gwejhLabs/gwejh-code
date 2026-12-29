#!/bin/sh
# Kesetaraan lexer self-hosting: keluaran harus sama persis dengan fixture,
# dan lexer harus sanggup men-tokenisasi dirinya sendiri serta contoh repo.
set -eu
cd "$(dirname "$0")/.."
./gw run selfhost/lexer.gw -- selfhost/fixture.gw > /tmp/gw-lexer-out.txt
diff -u selfhost/fixture-tokens.txt /tmp/gw-lexer-out.txt
./gw run selfhost/lexer.gw -- selfhost/lexer.gw > /tmp/gw-lexer-self.txt
grep -q '^keyword:fn$' /tmp/gw-lexer-self.txt
for f in examples/*.gw; do ./gw run selfhost/lexer.gw -- "$f" > /dev/null; done
echo "selfhost lexer ok"
