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

### 透明像素、预乘 Alpha 与渐变

超过 256 色的图片在量化时会自动应用以下保护，无需额外参数。

- 如果原图的全透明像素都是透明黑 `(0, 0, 0, 0)`，这些位置在压缩后仍为透明黑。
- 如果原图每个像素的 R、G、B 都不超过 A，压缩后也会保持这一约束，适用于预乘 Alpha 的 Spine 贴图。半透明像素仍会参与有损量化。
- 对连续的半透明渐变，pngmori 会在黑底和白底上逐块检查量化后的颜色误差、相邻像素的变化和突跳。普通抗锯齿边缘不会单独触发保护。渐变平滑时仍可使用索引色。
- 如果索引色会带来明显的色带或噪点，程序会尝试降低 RGBA 精度（输出标记为 `reduced precision`）。Alpha 最多变化 2，完全透明和完全不透明的像素保持原透明度。非预乘图片中，越透明的区域允许合并越多相近的 RGB 值。再次识别到已按此精度处理的渐变图时，只做无损优化。

对于检测到渐变的图片，程序还会比较无损优化的结果。只有比可用的无损版本再小至少 10% 时才采用有损结果。无损优化节省不足 10% 时，以原图作为比较基准。

已被旧版本改写的贴图请从原始资源重新压缩。再次压缩已有的索引色文件会保留现有像素，无法恢复原来的透明黑或渐变层级。

## 发布

手动运行 GitHub Actions 的 **Build and publish npm package** 可以构建六个平台并下载 `npm-package` 产物。

正式发布时，先同步更新 `package.json`、`Cargo.toml` 和 `Cargo.lock` 的项目版本。将更新说明写入带注释的 Git 标签（如 `v0.3.0`），推送标签触发 npm Trusted Publishing。确认 npm 发布成功后，使用 `gh release create v0.3.0 --verify-tag --notes-from-tag` 将该版本的说明同步到 [GitHub Releases](https://github.com/TheShowMy/pngmori/releases)。

## 许可证

pngmori 使用 [GPL-3.0-or-later](LICENSE)。npm 包中的 `source.tar.gz` 包含对应源码、构建工作流和带许可证的 Rust 依赖源码。解压后在 `pngmori-source` 中运行 `cargo build --release --frozen` 可用随附依赖离线构建。
