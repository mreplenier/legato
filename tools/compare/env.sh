# Sourced by the scripts: T = this folder, R = the repository, W = where the
# demo, its config and the captures go (under target/, so never committed).
T=$(cd "$(dirname "$0")" && pwd)
R=$(cd "$T/../.." && pwd)
W=${W:-$R/target/compare}
export W
mkdir -p "$W"
# A non-login sh does not read the profile that puts cargo on the PATH.
PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:$PATH"
# macOS has no timeout(1): an alarm, then the command in its place.
command -v timeout > /dev/null || timeout() { perl -e 'alarm shift; exec @ARGV' "$@"; }
# A port of one's own for the demo, so that several worktrees capture at once.
GO_PORT=${GO_PORT:-7799}
export GO_PORT
