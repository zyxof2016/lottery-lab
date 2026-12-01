# 彩票实验室

彩票实验室是一套本地运行的中文量化分析工作台。目前覆盖双色球、超级大乐透、福彩3D、快乐8、排列3、排列5、7星彩和七乐彩，提供独立选号策略、官方开奖、号码走势、自动留档、逐注结算和同预算复盘。

## 启动

在仓库根目录运行。需要 Rust 1.88+、Node.js 20+ 和 npm。Linux 编译环境需有 C 编译器、`pkg-config` 和 OpenSSL 开发库。

```bash
npm --prefix web ci
npm --prefix web run build
cargo run --locked
```

打开 [本地工作台](http://127.0.0.1:4174)。应用启动后会从官方数据源同步开奖。数据存入 `data/lottery.sqlite3`，后台每 5 分钟同步，顶部的「同步开奖」支持手动刷新。

前端开发时，在后端运行期间另开终端执行 `npm --prefix web run dev`。Vite 会将 `/api` 代理到默认后端地址。

在「号码走势」选择近 15、30、60 或 120 期，可按彩种切换号码区或位置，查看逐期开出点位、遗漏及统计。单号码区支持连线。样本内找不到更早命中时，遗漏标为「≥」。

## 购彩账本

- 按推荐买票后，在「推荐方案」或「留档记录」点击「记为已购」。单式可勾选实际买到的号码。复式和胆拖按整张票记录。
- 自己选号可在「购彩账本」点击「记录自选票」，按票面填写期号、玩法、票型、号码和倍数。打开账本会用已同步的官方开奖核奖。兑奖后填写实际到账金额，现金净额按实际到账减实付计算。
- 开奖后展开购买记录可核对开奖号码和票面高亮。复式、胆拖的中奖组合单独列出，可逐组查看奖级和对应奖金。
- 账本保存在当前浏览器。导出 JSON 备份后可以在其他浏览器导入。核奖接口接收期次和票面号码用于计算，实付和到账金额保存在浏览器。

## 留档和复盘

- 服务每 20 秒检查是否进入冻结窗口。福彩按北京时间 19:30 开始冻结、20:00 停止，体彩为 20:30 和 21:00。服务需要在该窗口内运行。每彩种每期冻结一次，每个玩法和票型同时冻结主策略、实验策略和随机对照。单式每组 8 注，复式和胆拖按票型展开的注数保存。
- 下一期按最新一期和常规开奖日历推算。休市、延迟或临时改期可以通过数据目录中的 `calendar.json` 指定。调整后重启服务。
- 档案保留票组、策略版本、开奖数据修订号、排序或组票依据以及 SHA-256 摘要。官方号码或奖额有更正时追加修订和结算，原档案继续可查。
- 「推荐理由与排序」列出候选生成、排序优先级、同分规则和每注实际指标。复式与胆拖可展开查看各区号码来源。历史回放逐期打开明细后可查看同一策略的入选依据、每注缺少的球或位置和本期奖级条件。
- 「留档实绩」只统计实际冻结且开奖的方案。「历史回放」按期用先前开奖滚动生成，单独展示。回放使用本地库现行的官方修订版。奖额未公布的对照组在逐期表中保留，汇总只使用可完整结算的共同期次。
- 在「推荐方案」选择玩法和票型。复式和胆拖使用对应彩种的推荐预设，可查看完整号码池、胆码、拖码、展开注数和模拟成本。大乐透追加按每一注展开后的基本单式追加。档案保存原始票型和完整展开结果，复盘按同玩法、同票型和同成本比较，旧档案按单式读取。奖金按官方普通奖级计算，推广派奖单独条件暂不计入。
- 复式和胆拖可切换到「自定义」，按号码区或数字位置指定号码个数，胆拖可分别指定胆码和拖码个数。表单实时试算注数和金额，单次推荐最多展开 512 注。自动留档采用默认个数，自定义票组可通过「记为已购」保存到购彩账本。
- 双色球、大乐透、七乐彩、快乐8支持对应复式和胆拖，快乐8选一使用单式或复式。福彩3D和排列3支持直选定位复式与组选复式，排列3的组选玩法提供胆拖，福彩3D胆拖按广东福彩组合购买方式展示。排列5提供直选定位复式，7星彩提供前六位、末位和全复式。
- 「算奖工具」按指定期次核对票面号码和倍数，显示奖级、税前奖金和待公布奖额。数字型单式可按票面顺序输入整注，复式和胆拖按号码区或位置填写。切换期次时保留号码，也可在「开奖历史」直接点击对应期次的「算奖」。

日历约定示例，可使用 `closedDates` 指定休市日，也可使用 `overrides` 为单个彩种期次指定新开奖日期。

```json
{
  "closedDates": ["2027-01-01"],
  "overrides": []
}
```

`overrides` 的记录字段为 `game`、`issue`、`date`，日期使用 YYYY-MM-DD。上例只说明文件格式，请按发行机构公告填写日期。新策略通过并行留档进入观察，每个彩种独立更新版本。回放结果用于研究策略，历史统计和策略评分不代表下一期的中奖概率。

## 代码结构

- `src/games/` 包含八个独立引擎，各自负责候选生成、组票、奖级判断和漏选归因。
- `src/official.rs` 校验和转换中国福彩网与中国体彩网的开奖数据。同步失败时继续使用本地已入库的数据。
- `src/service.rs` 管理任务、日历、方案预览和配对复盘。`src/store.rs` 管理 SQLite 留档、开奖修订和结算事务。
- `web/src/` 包含 React 页面、样式和数据组件。内嵌界面字体是 Noto Sans SC 子集，授权随构建输出保存在 `fonts/OFL.txt`。

默认监听 `127.0.0.1:4174`。环境变量 `LOTTERY_BIND`、`LOTTERY_DATA_DIR` 和 `LOTTERY_WEB_DIR` 可调整监听地址、数据目录和前端目录。

## Ubuntu 部署

运行 `cargo build --release --locked` 和 `npm --prefix web run build`。将生成的 `lottery-lab` 二进制及 `web/dist/` 放在 `/data/apps/lottery-lab/releases/<版本>/`，将 `current` 链接到该版本，并为服务用户准备可写的 `shared/data/` 目录。

将 `deploy/lottery-lab.service` 安装到 `/etc/systemd/system/`，执行 `sudo systemctl daemon-reload` 和 `sudo systemctl enable --now lottery-lab.service`。升级时先切换 `current`，再重启服务。SQLite 数据和日历配置使用同一个持久化目录。

将 `deploy/nginx.locations.conf` 加入现有 HTTPS 虚拟主机，配置检查通过后重新加载 Nginx。入口为 `/lottery-lab/`，健康检查为 `/lottery-lab/api/health`。

后续升级时，暂存本次变更并运行 `./deploy/release.sh "Update ticket forms"`。脚本会测试、构建、提交、推送并部署到当前生产服务器。可省略提交信息重新发布干净的 `main`。服务器检查失败时切回上一版本，升级前后的数据均使用 `shared/data/`。

## 检查

```bash
cargo fmt --check
cargo test --locked
npm --prefix web run build
```

单独验证重复冻结和官方更正，可运行 `cargo test --locked freeze_is_idempotent_and_corrections_append_settlements`。

## 规则来源

- [双色球规则变更公告](https://www.swlc.net.cn/article/403a79b8-ae7b-4e38-9b17-c98f454c03d1.html)
- [超级大乐透玩法与奖级规则](https://m.lottery.gov.cn/ksjz/m/yxgz_dlt/)
- [福彩3D规则](https://www.swlc.net.cn/games/3d.html)
- [快乐8规则](https://www.zhcw.com/c/2025-12-30/837757.shtml)
- [排列3现行玩法与奖级](https://www.gstc.org.cn/newsDetail/080300/79667)
- [排列5游戏规则](https://m.lottery.gov.cn/ksjz/plw/guize/)
- [7星彩游戏规则](https://www.gstc.org.cn/newsDetail/030600/030604)
- [七乐彩游戏规则](https://www.gxcaipiao.com.cn/rule/qlc.html)
- [体彩销售截止和开奖时间公告](https://m.lottery.gov.cn/xxgk/tzggz/20221220/10027143.html)
- [体彩定位复式购买方式](https://www.gstc.org.cn/newsDetail/160700/75847)
- [排列3组选复式和胆拖](https://www.gstc.org.cn/newsDetail/080300/79671)
- [广东福彩3D组合购买方式](https://www.gdfc.org.cn/datas/content/content_259772.html)
