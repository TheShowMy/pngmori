# pngmori

pngmori 是用 Rust 编写的离线 PNG 压缩命令行工具。它将图像量化为索引色，并在平滑的不透明区域减少量化产生的孤立色点。动画 PNG 和 16 位 PNG 会原样复制。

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
