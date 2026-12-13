# The engine in a container: `balaur` and the libraries it needs, nothing else.
#
# Not a build service's image. Mount a project and get an export, which is as
# useful in somebody's GitHub Actions job as it is in Forge — the only thing
# either supplies is the mounts and the environment described in export.sh.
#
# The binary is copied from the build that produced it rather than downloaded
# from a release, so the image cannot disagree with the run that made it, and
# `main` has an image before it has a release.
#
# Multi-arch by the usual TARGETARCH switch. The editor tarballs are named
# `x64`/`arm64` and Docker says `amd64`/`arm64`, so CI lays the binaries out
# under docker's spelling and this file does not have to know about either.

# accord (github.com/MiloLug/dine-accord, MIT), which takes Apple's actool's
# arguments and writes the same `Assets.car` on Linux: an iOS export's icon in
# the asset catalog App Store Connect requires, where a Mac's Xcode would
# compile it. Built from one commit, so the image cannot change under it, and
# on the build machine for the image's architecture (its C, lzfse's, with the
# cross gcc and that architecture's C library, whose headers the gcc does not
# bring), never under qemu.
FROM --platform=$BUILDPLATFORM rust:1.89-bookworm AS accord
ARG BUILDARCH
ARG TARGETARCH
ARG ACCORD_REV=b61b5620ff2a80321fe780815e792124b4f9a57d
RUN set -eux; \
    case "${TARGETARCH}" in \
        amd64) triple=x86_64-unknown-linux-gnu; gnu=x86_64-linux-gnu ;; \
        arm64) triple=aarch64-unknown-linux-gnu; gnu=aarch64-linux-gnu ;; \
        *) echo "no accord for ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    if [ "${TARGETARCH}" != "${BUILDARCH}" ]; then \
        apt-get update; \
        apt-get install -y --no-install-recommends \
            "gcc-$(echo "${gnu}" | tr _ -)" "libc6-dev-${TARGETARCH}-cross"; \
        rm -rf /var/lib/apt/lists/*; \
    fi; \
    rustup target add "${triple}"; \
    upper="$(echo "${triple}" | tr a-z- A-Z_)"; \
    export "CARGO_TARGET_${upper}_LINKER=${gnu}-gcc" "CC_$(echo "${triple}" | tr - _)=${gnu}-gcc"; \
    cargo install --locked --root /opt/accord --target "${triple}" \
        --git https://github.com/MiloLug/dine-accord --rev "${ACCORD_REV}" accord

# Refresh the ad hoc Apple signature after sealing, before any store signature.
FROM debian:bookworm-slim AS adhoc
ARG TARGETARCH
ARG RCODESIGN_VERSION=0.29.0
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl
RUN set -eux; \
    case "${TARGETARCH}" in \
      arm64) rc_arch=aarch64 ;; \
      amd64) rc_arch=x86_64 ;; \
      *) echo "unsupported architecture ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    curl -fsSL --retry 5 --retry-delay 2 --retry-all-errors -o /tmp/rcodesign.tar.gz \
      "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F${RCODESIGN_VERSION}/apple-codesign-${RCODESIGN_VERSION}-${rc_arch}-unknown-linux-musl.tar.gz"; \
    tar xzf /tmp/rcodesign.tar.gz -C /tmp; \
    mv /tmp/apple-codesign-*/rcodesign /usr/local/bin/rcodesign; \
    chmod +x /usr/local/bin/rcodesign; \
    rm -rf /tmp/rcodesign.tar.gz /tmp/apple-codesign-*

FROM debian:bookworm-slim AS engine
COPY --from=adhoc /usr/local/bin/rcodesign /usr/local/bin/rcodesign

ARG TARGETARCH

# `libasound2` and `libudev1` are the binary's own NEEDED libraries — it is the
# editor build, so it links audio and device enumeration even when all it is
# asked for is a headless export. Without them it does not load at all.
#
# No git: a checkout belongs to whatever drives this container, and Forge's
# sandbox has no network to clone with anyway.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        libasound2 \
        libudev1 \
        tar \
        xz-utils \
        zip \
    && rm -rf /var/lib/apt/lists/*

# clang and lld build a game's scripts as native code for every target but the
# web, iOS and Android included (`[export] native_scripts`).
# Bookworm's default LLVM, which ran the C bit for bit on macOS, the iOS
# simulator and Android. Its `ld64.lld` is only in the versioned directory, so
# that directory is BALAUR_LLVM, where the exporter looks first.
ARG LLVM=14
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        clang-${LLVM} \
        lld-${LLVM} \
    && rm -rf /var/lib/apt/lists/*
ENV BALAUR_LLVM=/usr/lib/llvm-${LLVM}/bin
RUN for tool in clang ld.lld ld64.lld lld-link; do \
        "${BALAUR_LLVM}/${tool}" --version >/dev/null || exit 1; \
    done

COPY --from=accord /opt/accord/bin/accord /usr/local/bin/accord
RUN accord --help >/dev/null
COPY dist/linux-${TARGETARCH}/balaur /usr/local/bin/balaur
COPY export.sh /usr/local/bin/balaur-export

# A binary that cannot load is an image that should not have been published.
# This check is the reason the two libraries above are in the list: it failed
# here first, rather than in somebody's build an hour later.
RUN chmod +x /usr/local/bin/balaur /usr/local/bin/balaur-export \
    && balaur --version

# Never root. Whatever runs here is somebody else's project.
RUN useradd --create-home --uid 10001 builder
USER builder

WORKDIR /work

# No ENTRYPOINT: a caller names the command, so what runs is visible in the job
# spec rather than baked in. `balaur-export` is the convenience; `balaur` is
# the whole CLI for anyone who wants something else.
CMD ["/usr/local/bin/balaur-export"]


# ---------------------------------------------------------------------------
# The same engine, plus the Android SDK, published as a separate tag.
#
# `balaur export --target android` produces an installable APK or AAB only when
# it can find `aapt2`, `zipalign` and `apksigner`, which live in the SDK's
# build-tools. Without them the export is the Android *layout* — correct, but
# not something a phone installs.
#
# A separate tag because the SDK is an order of magnitude larger than the
# engine, and a job exporting linux-x64 should not pull a gigabyte of Android
# tooling to do it. A build service that must serve every target uses this one;
# a project's own CI usually wants `:<version>` instead.
#
# ## It builds for arm64 too, which took some doing
#
# Google publishes `aapt2` and `zipalign` as x86-64 Linux binaries and nothing
# else, so the obvious conclusion is that this image is amd64-only — and that
# would mean an arm64 fleet cannot build Android at all, which is a real
# constraint for anyone on Ampere or Graviton.
#
# It is avoidable. `apksigner` is a JAR and already runs anywhere. The other
# two run under `qemu-user-static` once an x86-64 loader and its libraries are
# present, which Debian's multiarch supplies. Both are short steps next to the
# export itself, so the emulation costs little.
# ---------------------------------------------------------------------------
FROM engine AS android

ARG TARGETARCH

USER root

# `apksigner` is a JAR with a shell wrapper, so the SDK needs a JDK next to it.
# Headless: nothing here draws.
#
# On arm64, additionally: qemu to run the two x86-64 tools, and the amd64 libc
# and libstdc++ they are linked against. `dpkg --add-architecture` is what
# makes those installable beside the native ones.
RUN set -eux; \
    if [ "${TARGETARCH}" = "arm64" ]; then dpkg --add-architecture amd64; fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        curl \
        default-jdk-headless \
        unzip; \
    if [ "${TARGETARCH}" = "arm64" ]; then \
      apt-get install -y --no-install-recommends \
        qemu-user-static \
        libc6:amd64 \
        libstdc++6:amd64 \
        zlib1g:amd64; \
    fi; \
    rm -rf /var/lib/apt/lists/*

ENV ANDROID_HOME=/opt/android-sdk
# Pinned rather than "latest": a build-tools release that changes under a
# reproducible export is the kind of difference nobody can explain afterwards.
ARG ANDROID_BUILD_TOOLS=35.0.0
ARG ANDROID_PLATFORM=android-35
ARG ANDROID_CMDLINE_TOOLS=11076708

# `--retry-all-errors`, not just `--retry`: dl.google.com ends a stream with
# HTTP/2 INTERNAL_ERROR (curl 92), which plain --retry does not cover, and one
# flake there fails the whole multi-arch build.
RUN set -eux; \
    mkdir -p "${ANDROID_HOME}/cmdline-tools"; \
    curl -fsSL --retry 5 --retry-delay 2 --retry-all-errors -o /tmp/tools.zip \
      "https://dl.google.com/android/repository/commandlinetools-linux-${ANDROID_CMDLINE_TOOLS}_latest.zip"; \
    unzip -q /tmp/tools.zip -d "${ANDROID_HOME}/cmdline-tools"; \
    mv "${ANDROID_HOME}/cmdline-tools/cmdline-tools" "${ANDROID_HOME}/cmdline-tools/latest"; \
    rm /tmp/tools.zip; \
    yes | "${ANDROID_HOME}/cmdline-tools/latest/bin/sdkmanager" --licenses >/dev/null; \
    "${ANDROID_HOME}/cmdline-tools/latest/bin/sdkmanager" \
      "platform-tools" \
      "platforms;${ANDROID_PLATFORM}" \
      "build-tools;${ANDROID_BUILD_TOOLS}" >/dev/null; \
    chmod -R a+rX "${ANDROID_HOME}"; \
    if [ "${TARGETARCH}" = "arm64" ]; then \
      for tool in aapt2 zipalign; do \
        real="${ANDROID_HOME}/build-tools/${ANDROID_BUILD_TOOLS}/${tool}"; \
        mv "$real" "${real}.x86_64"; \
        printf '#!/bin/sh\nexec qemu-x86_64-static "%s.x86_64" "$@"\n' "$real" >"$real"; \
        chmod +x "$real"; \
      done; \
    fi; \
    "${ANDROID_HOME}/build-tools/${ANDROID_BUILD_TOOLS}/aapt2" version; \
    "${ANDROID_HOME}/build-tools/${ANDROID_BUILD_TOOLS}/apksigner" version

# bundletool makes the App Bundle Play takes for a new app. Google ships it
# apart from the SDK, and `balaur export --bundle aab` looks for it beside the SDK,
# so that is where it goes. Pinned for the same reason build-tools is.
ARG BUNDLETOOL_VERSION=1.18.3
RUN set -eux; \
    curl -fsSL --retry 5 --retry-delay 2 --retry-all-errors \
      -o "${ANDROID_HOME}/bundletool.jar" \
      "https://github.com/google/bundletool/releases/download/${BUNDLETOOL_VERSION}/bundletool-all-${BUNDLETOOL_VERSION}.jar"; \
    chmod a+r "${ANDROID_HOME}/bundletool.jar"; \
    java -jar "${ANDROID_HOME}/bundletool.jar" version

# The debug keystore, generated here rather than on first use.
#
# `apksigner` signs an unreleased build with Android's debug identity, and the
# engine creates that keystore the first time it needs one — under $HOME, which
# on a read-only root cannot be written. The export got as far as the layout
# and then failed with `Read-only file system`. Baking it in means the image
# arrives able to do the job, with nothing to set up at run time.
#
# It is the well-known debug identity, not a secret: alias `androiddebugkey`,
# password `android`, the same values every Android SDK ships. It installs on a
# device and is refused by every store, which is exactly what it is for. A real
# release key belongs in `[export] android_keystore`, and never in an image.
RUN install -d -o builder -g builder /home/builder/.android \
    && keytool -genkeypair \
        -keystore /home/builder/.android/debug.keystore \
        -storepass android -keypass android \
        -alias androiddebugkey \
        -keyalg RSA -keysize 2048 -validity 10950 \
        -dname "CN=Android Debug,O=Android,C=US" \
    && chown builder:builder /home/builder/.android/debug.keystore

USER builder
