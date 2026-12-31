#!/usr/bin/env bash
# 사용법: ci_selfcheck.sh 실행파일 report.txt경로
# 빌드, 실행, GPU 초기화, FPS 검증을 따로 기록한다.
# 실행·GPU·모델 점검 실패는 작업 실패, FPS 미달만 있으면 경고 (GPU 없는 서버).
exe=$1 report=$2
rm -f "$report"
"$exe" --auto-exit &
pid=$!
for _ in $(seq 120); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
code=timeout
if kill -0 "$pid" 2>/dev/null; then
  kill "$pid" 2>/dev/null
else
  wait "$pid"
  code=$?
fi
[ -f "$report" ] && cat "$report"

build=PASS run=FAIL gpu=NOT_CHECKED fps=NOT_CHECKED model=NOT_CHECKED
if [ -f "$report" ]; then
  [ "$code" = 0 ] && run=PASS
  if grep -qE '^\[(FAIL|실패)\] (Run|실행):' "$report"; then run=FAIL; else
    gpu=FAIL fps=FAIL model=PASS
    grep -qE '^\[(PASS|통과)\] GPU:' "$report" && gpu=PASS
    grep -qE '^\[(PASS|통과)\] (Frame rate|화면 속도):' "$report" && fps=PASS
    grep -E '^\[(FAIL|실패)\]' "$report" | grep -qvE '\] (GPU|Frame rate|화면 속도):' && model=FAIL
  fi
fi

summary=${GITHUB_STEP_SUMMARY:-/dev/stdout}
{
  echo "### 실행 확인 ($(uname -s) $(uname -m))"
  echo "| 항목 | 결과 |"
  echo "|---|---|"
  echo "| 빌드 | $build |"
  echo "| 실행 (종료 코드 $code) | $run |"
  echo "| GPU 초기화 | $gpu |"
  echo "| FPS 검증 (20 이상) | $fps |"
  echo "| 모델 점검 | $model |"
} >>"$summary"

[ "$fps" = FAIL ] && echo "::warning::FPS 검증 실패 (빌드 실패 아님)"
if [ "$run" != PASS ] || [ "$gpu" != PASS ] || [ "$model" != PASS ]; then
  echo "::error::실행=$run GPU=$gpu 모델 점검=$model"
  exit 1
fi
