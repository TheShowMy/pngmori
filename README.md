# pngmori

pngmori 是用 Rust 编写的离线 PNG 压缩命令行工具。它将图像量化为索引色，并在平滑的不透明区域减少量化产生的孤立色点。动画 PNG 和 16 位 PNG 会原样复制。

## 通过 npm 安装

需要 Node.js 22 或更高版本。预编译二进制支持 macOS、Linux 和 Windows 的 x64 与 ARM64。Linux 二进制静态链接 musl。

```sh
npm install -g pngmori
pngmori --help
```

## 从源码构建

在项目目录中运行：

```sh
cargo build --release --locked
```

Windows 构建产物为 `target/release/pngmori.exe`。要将命令安装到 Cargo 的可执行目录，可以运行 `cargo install --path . --locked`。

## 用法

```sh
pngmori input.png
pngmori input.png output.png
```

省略输出路径时，程序会在原图旁生成 `input.min.png`。若目标文件已存在，程序会退出并提示选择新路径。

## 发布

手动运行 GitHub Actions 的 **Build and publish npm package** 可以构建六个平台并下载 `npm-package` 产物。推送与 `package.json` 版本一致的 Git tag（如 `v0.1.0`）会触发 npm Trusted Publishing。发布新版本前，同步更新 `package.json`、`Cargo.toml` 和 `Cargo.lock` 的项目版本。

## 许可证

pngmori 使用 [GPL-3.0-or-later](LICENSE)。npm 包中的 `source.tar.gz` 包含对应源码、构建工作流和带许可证的 Rust 依赖源码。解压后在 `pngmori-source` 中运行 `cargo build --release --frozen` 可用随附依赖离线构建。
