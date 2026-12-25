#!/bin/bash
# The typing tests: real keys in long documents, at places drawn by chance (about a minute).
#
#   tools/typing_test.sh build                        build the tests (again after each change)
#   tools/typing_test.sh short                        the short cases, for the regular check
#   tools/typing_test.sh run <names>                  other tests of writer, by their names
#   tools/typing_test.sh long <parts> <places> [text] [tables] [borders] [adoc] [pastes] [cellpastes] [headers] [boxes] [notes] [drawings] [markdown]
#                                                     new places in new documents each time
#
# DOCS=<folder of docx files, md files for markdown> for `long` (without it, the manuals of this repository).
# SEED=<n> repeats a run (the seeds are in target/typing/out/seeds.log). ONLY=Delete,Join takes
# some of the operations, by their names in input_real_tests.rs. LIMIT=<seconds> for each part.
cd "$(dirname "$0")/.." || exit 1
T=$PWD/target/typing/out
# The tests must stay in a folder named `deps`: `book::lang::home` knows a test program by it and
# keeps it away from the real settings of the user. The home folder of their own is the second guard
W=$T/deps/wtest
H=${TMPDIR:-/tmp}/ow-typing-home
mkdir -p "$T/deps" "$H"
export PYO3_PYTHON=${PYO3_PYTHON:-$PWD/.venv/bin/python} RUST_MIN_STACK=268435456
export LD_LIBRARY_PATH=$PWD/.venv/lib DYLD_FALLBACK_LIBRARY_PATH=$PWD/.venv/lib
case $1 in
build)
  cargo test -q --profile typing -p writer --lib --no-run 2>&1 | grep -A9 "^error"
  B=$(ls -t target/typing/deps/writer-* | grep -v '\.' | head -1)
  cp "$B" "$W" && ls -la "$W";;
short) cd writer && HOME=$H "$W" input_tests;;
run) shift; cd writer && HOME=$H "$W" "$@";;
long)
  P=$2; N=$3; shift 3; K=${*:-text tables borders adoc pastes cellpastes}
  rm -f "$T"/out.*
  cd writer || exit 1
  export HOME=$H
  export OFFICEWORK_TYPING_SEED=${SEED:-$(date +%s)}
  [ -n "$ONLY" ] && export OFFICEWORK_TYPING_ONLY=$ONLY
  [ -n "$DOCS" ] && export OFFICEWORK_TYPING_DOCS=$DOCS
  echo "seed $OFFICEWORK_TYPING_SEED" | tee -a "$T/seeds.log"
  for k in $K; do
    n=$k; [ "$k" = text ] && n=typing
    for i in $(seq 0 $((P-1))); do
      OFFICEWORK_TYPING_PART=$i/$P OFFICEWORK_TYPING_PLACES=$N OFFICEWORK_TYPING_OUT=$T/out.$k.$i \
        timeout "${LIMIT:-60}" "$W" "_tests::${n}_in_long" --nocapture > "$T/out.$k.$i.log" 2>&1 &
    done
  done
  wait
  python3 -I - "$T" $K <<'PY'
import sys,glob,re,collections
T=sys.argv[1]
for k in sys.argv[2:]:
    n=collections.Counter(); ex={}; ed=0; docs=0; sec=0
    for f in glob.glob(f'{T}/out.{k}.*'):
        t=open(f,errors='replace').read()
        if f.endswith('.log'):
            m=re.findall(r'^\S+\.(?:docx|adoc|md): ([\d.]+)s',t,re.M); docs+=len(m); sec+=sum(map(float,m))
            for l in re.findall(r"panicked at .*\n.*",t):
                if 'edits' not in l: n['PANIC '+l[:200]]+=1
            continue
        for l in t.splitlines():
            a=l.split('\t')
            if a[-1]=='edits': ed+=int(a[0]); continue
            if len(a)>=5: key='\t'.join(a[1:4]); n[key]+=int(a[0]); ex.setdefault(key,a[4].split(' ;; ')[0])
    print(f'== {k}: {docs} documents, {ed} edits, {sum(n.values())} faults of {len(n)} kinds, {sec:.0f}s')
    for q,c in n.most_common(38): print(c,q,'  <-',ex.get(q,'')[:90],sep='\t')
PY
  ;;
*) sed -n '2,13p' "$0"; exit 2;;
esac
