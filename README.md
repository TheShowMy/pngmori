# pngmori

pngmori 是用 Rust 编写的离线 PNG 压缩命令行工具。对超过 256 种颜色的图片，它会尝试量化为索引色，并在平滑的不透明区域减少量化产生的孤立色点。动画 PNG 和 16 位 PNG 会原样复制。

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
pngmori input.png -o output.png
pngmori --in-place input.png
pngmori --help
pngmori --version
```

省略输出路径时，程序会在原图旁生成 `input.min.png`。使用 `-o` 或第二个位置参数可以指定新的输出文件，已有文件会被保留。

`-i` 或 `--in-place` 会在压缩至少节省 10% 时直接替换原图。这个模式只能用于普通文件路径，并且需要单独使用。跳过压缩时，原图和修改时间都会保留。

解码后最多有 256 种颜色的图片只做无损优化。颜色数量按像素的 R、G、B、A 四个分量计算，适用于索引色、灰度和真彩色 PNG。量化到 256 色以内的图片再次压缩时会保留像素值。无损优化节省不足 10% 时，另存会逐字节复制，原地模式会跳过。

### 透明像素与预乘 Alpha

超过 256 色的图片在量化时会自动应用两项独立保护，无需额外参数。

- 如果原图的全透明像素都是透明黑 `(0, 0, 0, 0)`，这些位置在压缩后仍为透明黑。
- 如果原图每个像素的 R、G、B 都不超过 A，压缩后也会保持这一约束，适用于预乘 Alpha 的 Spine 贴图。半透明像素仍会参与有损量化。

已被旧版本改写的贴图请从原始资源重新压缩。再次压缩已有的索引色文件会保留现有像素，无法恢复原来的透明黑。

## 发布

手动运行 GitHub Actions 的 **Build and publish npm package** 可以构建六个平台并下载 `npm-package` 产物。推送与 `package.json` 版本一致的 Git tag（如 `v0.1.0`）会触发 npm Trusted Publishing。发布新版本前，同步更新 `package.json`、`Cargo.toml` 和 `Cargo.lock` 的项目版本。

## 许可证

pngmori 使用 [GPL-3.0-or-later](LICENSE)。npm 包中的 `source.tar.gz` 包含对应源码、构建工作流和带许可证的 Rust 依赖源码。解压后在 `pngmori-source` 中运行 `cargo build --release --frozen` 可用随附依赖离线构建。
