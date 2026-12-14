# Rust 磁盘视频重组验证包

本包演示在可控条件下从小型合成镜像恢复 H.264 MP4。只为研究准备，不能用作真实磁盘恢复产品，也不包含付费产品代码。配套报告第四节解释实验。

## 已有结果

- results/paired 包含 42 个合成镜像的逐案结果 cases.csv、原始和候选哈希及物理块位置 manifest.json、shuffle-2 的输出 sample-map.csv、工具版本 versions.txt。
- results/blind 包含 36 个隐藏真实块大小的乱序镜像案例，见 blind.csv 与 blind.json。examine 分别试 32/64/128 KiB 三个值，不读取真值位置或原件。matching_size_log 是评分后按真值显示的诊断，未参与决策。
- results/one 下有同样两组任务，唯一变动是每个未固定块至少要求一个可检查的视频样本起点，默认原型要求两个。单锚点组是探索性调参。
- 本目录为原始实验验证包的代码与结果部分。

## 复现环境

在 64 位 macOS 上运行。需要 Python 3.10 以上、现代稳定版 rustc（本次 1.94.1）、FFmpeg（本次 9.0.1，带 libx264、AAC、lavfi）和命令行版 PhotoRec 7.2。PhotoRec 仅用于 A 组和阈值对照，不随包分发。本次从 [官方源代码](https://www.cgsecurity.org/testdisk-7.2.tar.bz2) 构建，源压缩包 SHA-256 为 f8343be20cb4001c5d91a2e3bcd918398f00ae6d8310894a5a9f2feb813c283f，参阅[编译说明](https://www.cgsecurity.org/testdisk_doc/compilation.html)。脚本不安装任何依赖。不同编码器构建或系统可能改变码流和结果。

在包目录打开终端，下列输出目录必须尚不存在。将命令里的 PhotoRec 路径改成本地实际可执行文件路径，第二条可独立运行。

```sh
python3 bench.py /path/to/photorec new-paired
python3 blind.py new-blind
python3 sensitivity.py /path/to/photorec new-one
```

脚本使用新建临时目录编译，生成噪声背景和测试图案视频，仅把生成的 disk.img 交给重组程序和对照工具。逐例评分后清除临时视频及镜像。原型限小于等于 128 MiB 的普通 .img 文件，每次整图载入，只对本实验输入设计。不要用于设备、外来损坏文件或重要资料。

## 如何解读

- cases.csv 中 originals 是该镜像目标数，exact 是原片 SHA-256 去重匹配个数，output 是输出数量，unmatched 是未匹配输出数，unmatched_decodable 指未匹配但通过外部 FFmpeg 严格音视频解码的数量。解码不是 Rust 重组的一部分。
- linear 连续，two 两条视频按块交替，shuffle 单片乱序，erase 中间一块清零，nometa 仅改写 moov 标识，ambiguous 添加一个相似候选，bitflip 在中间块改动一个字节。前 3 类用于无损恢复，后 4 类用于检查失败行为。
- A 组 Rust 知道块大小，PhotoRec 启用整图 mov 自动扫描，不做人工拼接。其余条件见脚本。不可据此评价全部 PhotoRec 功能。
- blind.csv 中 exact 是唯一且一致，abstain 是无输出，multiple 是多个不同候选，wrong 是唯一但不一致。B 组每个分辨率 4 个不同片段，每个片段按 3 种块长重复布局。三种块大小均为零偏移对齐。
- 镜像 allocation 和 sample-map.csv 块号从 0 开始。检查同一镜像两次运行时，先比 image_sha256，再比状态和 exact。实验结果无法外推真实卡、付费软件或所有文件系统。

