# PassGen-Next v0.2.0 第三方许可证声明

本文件由构建时 `Cargo.lock` 与本机 cargo registry 中的许可证文件自动整理生成（2026-12-15）。Windows ARM64 与 x64 链接的外部 crate 集合相同（仅目标库不同）；Android `.so` 链接集合按 `aarch64-linux-android` 目标单独列出。

## 链接进 Windows EXE（ARM64 与 x64 相同）的外部 crate

| Crate | SPDX 许可（crate 元数据） | 仓库 | 版权行（摘自 crate LICENSE） |
|---|---|---|---|
| cfg-if 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | Copyright (c) 2014 Alex Crichton |
| getrandom 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | Copyright (c) 2018-2025 The rust-random Project Developers<br>Copyright (c) 2014 The Rust Project Developers |
| windows-sys 0.59.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows-targets 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_aarch64_msvc 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| zeroize 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | Copyright (c) 2018-2026 The RustCrypto Project Developers |

注：x86_64 链接集为：cfg-if 1.0.5, getrandom 0.3.4, windows-sys 0.59.0, windows-targets 0.52.6, windows_x86_64_msvc 0.52.6, zeroize 1.9.2。

## 链接进 Android `libpassgen_android.so`（arm64-v8a）的外部 crate

| Crate | SPDX 许可（crate 元数据） | 仓库 | 版权行（摘自 crate LICENSE） |
|---|---|---|---|
| cfg-if 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | Copyright (c) 2014 Alex Crichton |
| getrandom 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | Copyright (c) 2018-2025 The rust-random Project Developers<br>Copyright (c) 2014 The Rust Project Developers |
| libc 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | Copyright (c) The Rust Project Developers |
| zeroize 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | Copyright (c) 2018-2026 The RustCrypto Project Developers |

## `Cargo.lock` 中存在、但未链接进任一正式产物的包（其它目标平台解析用）

| Crate | SPDX 许可（crate 元数据） | 仓库 | 版权行（摘自 crate LICENSE） |
|---|---|---|---|
| r-efi 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi | (see crate LICENSE files) |
| wasip2 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wasi-rs | (see crate LICENSE files) |
| windows_aarch64_gnullvm 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_i686_gnu 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_i686_gnullvm 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_i686_msvc 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_x86_64_gnu 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_x86_64_gnullvm 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| windows_x86_64_msvc 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Copyright (c) Microsoft Corporation. |
| wit-bindgen 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wit-bindgen | (see crate LICENSE files) |

说明：涉及 MIT/Apache-2.0 双授权的 crate，任一许可成立即可使用；本项目自身采用 MIT（见仓库根 `LICENSE`）。Kotlin/JDK/Gradle/Android SDK 等构建工具与平台库不属于本声明范围，其许可遵循各官方发行条款，APK 内仅包含上节列出的 Rust 静态链接组件与平台框架引用。

