// The first thing that runs in a sandbox. Its exit code is the only thing that it can tell the plugin.

export const NO_PROGRAMS = 70;
export const OTHER_PROGRAMS = 71;

export const BOOT = `
folder="\${HOME:=/root}/.huxflux-run"
export HOME
mkdir -p "$folder" && chmod 700 "$folder" && cd "$folder" || exit 1
for name in huxflux hux; do
  found="$(command -v "$name")" || exit ${NO_PROGRAMS}
  ln -sf "$found" "$name"
done
[ -z "$HUXFLUX_VERSION" ] || [ "$(./huxflux --version)" = "huxflux $HUXFLUX_VERSION" ] || exit ${OTHER_PROGRAMS}
printf %s "$HUXFLUX_CODE" > code
printf %s "$HUXFLUX_SCRIPT" > run.sh
unset HUXFLUX_CODE HUXFLUX_SCRIPT HUXFLUX_VERSION
exec sh run.sh > log 2>&1
`;
