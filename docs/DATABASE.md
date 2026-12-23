# SQLite 设计草案（尚未建库）

evidence.db 保存公共证据，personal.db 以稳定 UUID 引用研究，保存收藏和笔记。跨库引用由应用检查。更新公共库时保留个人记录并提示失联引用。密钥不进入数据库或分享包。

## 关系和约束

- trials 以 UUID 为主键，规范化非空登记号唯一。publications 与 trials 通过 trial_publications 多对多关联，非空 DOI、PMID 分别去重。附件只存相对路径和内容摘要。
- analyses 归属单项研究，记录数据截止日、随访时间和单位、分析类型。analysis_publications 关联各次发表。更新随访必须新增分析，禁止覆盖旧值。
- results 绑定分析、人群、终点、试验组、参考组、时间点与指标。保存原始文字、数值、区间、单位和方向。计算值记录公式与输入引用。未提取、未报告和不适用单独编码，不用零代替。
- citations 从结果定位至具体发表、附件版本、页码、图表或原文片段。审核绑定内容版本，修改后需重新审核。正式视图只展示已通过且有出处的版本。
- FTS5 对研究简称、标题、别名建索引，验证中文短词和英文连字符检索。专业分类使用 tags 与 trial_tags。

## 迁移验收

逐连接启用外键。按 user_version 在事务内升级。升级前用 SQLite 在线备份 API 生成快照，附文件清单和校验值。恢复至临时目录，验证 integrity_check、foreign_key_check 和附件后才切换。用同一研究两次随访、一次分析两篇发表、个人收藏跨版本保留作为回归样例。

## 0.1.2 已实现的数据库版本 1

本版只保存草稿。evidence.db 中 trials.id 使用随机 128 位十六进制标识或固定演示 ID。deleted 为软删除标志，rev 用于拒绝旧版本写入。draft_fields.field 按 main.rs 中 ROWS 顺序从 0 到 19，发布后不可重排。personal.db 的 favorites.id 引用同一标识。上述正式研究关系仍为后续设计。
