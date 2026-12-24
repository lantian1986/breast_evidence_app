# 智能导入中心 · V0.1.10

打开左栏「智能导入中心」，非编辑状态也可直接拖入主窗口，或使用 --import 启动参数。预览队列仅本次运行有效。可向主资料库和导入列表任意位置拖放多个本地文件。若鼠标显示禁止，请检查软件和资源管理器是否均以普通权限运行。退出编辑或阅读后再拖入。也可在程序未启动时把文件拖到 EXE 图标。

1. **文件**。选择临床研究或临床指南，把 PDF、JSON 或文件夹拖到导入区域，或点击按钮多选。仅扫描目录第一层，单份 PDF 上限 300 MB。读取文件名、PDF 属性、XMP 和首页文字。扫描件不做 OCR。识别到多个同类候选时默认不选，不猜测编号。
2. **编号**。粘贴纯数字 PMID、PubMed 详情页地址、DOI 或 doi.org 地址，用空格或换行分隔，点「识别编号」。多个编号各自预览。请只粘贴编号，避免把年份当作 PMID。
3. **联网**。拖入或选择 PDF 后默认自动联网补全。如需离线，在导入中心点「自动联网补全题录」切换到「仅本地识别」，本次运行内有效。编号和重试可点「手动补全题录」。通过 Windows 系统 curl 查询 Europe PMC，必要时用 Crossref 补查 DOI。只提交标识符，不上传 PDF 或卡片正文。请核对匹配的题名、作者、期刊和发表时间。网络不可用仍可保存本地草稿。
4. **预览**。点击题名查看字段和页码关联数量。勾选要写入的项目，点「确认导入」。同一文件内容、编号、同名同版本或同一 NCT 会提示。已有卡片命中明确编号时，独立 PDF 可仅附加到该卡片。不会覆盖原字段。新随访请核对后在已有卡片关联。清空预览不删除已入库内容。
5. **核对**。保存后到研究库或临床指南检查「原文」。批量逐条提交，错误项可修正后重新添加。入库仅为草稿，不自动核定临床结果。

## JSON v1

使用 UTF-8，可参考随包的 import-example.json。根对象仅含数字 version（1）和 records 数组。每条记录可用以下键，未识别的键会报错。

- kind 必填，trial 代表研究，guide 代表指南。title 必填，作为显示名。
- tags 为字符串数组。pmid 和 doi 为原始标识符字符串，分别使用纯数字及 10. 开头的编号。
- fields 为字段名与字符串的映射；省略未报告项。研究字段 nct、description、design、eligibility、arms、endpoint、population、sample、baseline、nodes、analysis、followup、results、source、publication、identifiers、attachment、location。
- 指南字段 organization、version、population、stage、question、scope、recommendation、strength、grade、limits、updated、changes、previous、notes、source、identifiers、attachment、location。
- pdf 为同目录或子目录中一份 PDF 的相对路径，例如 papers/article.pdf。citations 为字段与 PDF 物理页序号数组的映射，从 1 开始。例如 "citations":{"results":[2,3]}。文件缺失、越界页码和上级目录路径会阻止本条写入。

备份文件 .bebak 仍从「备份与迁移」恢复。JSON 不是整库备份。

V0.1.8 支持指南 chapters 和 recommendations 数组，详见 [指南说明](GUIDES.md) 和 [双版本示例](guide-example.json)。
V0.1.9 支持逐页解析和可选的 [AI 结构化提取](AI.md)。确认发送会把该 PDF 可读取的全文与页码提交给所配置的模型。
