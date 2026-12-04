# Sourced by the packaging scripts: what a binary says of its build at run
# time (balaur_core/src/build_info.rs, balaur_cli/src/version.rs).

# The tag on a tagged build, nightly-<sha> otherwise.
# A container job's checkout is another user's, so git refuses it unless
# told it is safe; a failed `$(…)` inside `export` stopped nothing.
commit=$(git -c safe.directory="$PWD" rev-parse HEAD)
if [[ ${GITHUB_REF:-} == refs/tags/* ]]; then
  export BALAUR_BUILD=${GITHUB_REF#refs/tags/}
else
  export BALAUR_BUILD="nightly-${commit:0:7}"
fi
export BALAUR_COMMIT=$commit
