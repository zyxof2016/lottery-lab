use super::{dlt, qxc, settle_ticket};
use crate::domain::{Diagnosis, Draw, Game, Plan, Role};

pub fn legacy_order(game: Game, plan: &Plan) -> Vec<String> {
    use crate::domain::Form;
    let versions = match game {
        Game::Ssq => ["balanced-v1", "wide-v1"],
        Game::Dlt => ["overlap-v1", "joint-v1"],
        Game::Fc3d => ["digits-v1", "sum-v1"],
        Game::Kl8 => ["coverage-v1", "pairs-v1"],
        Game::Pl3 => ["sum-span-v1", "sum-spread-v1"],
        Game::Pl5 => ["frequency-rotate-v1", "gap-rotate-v1"],
        Game::Qxc => ["last-spread-v1", "front-coverage-v1"],
        Game::Qlc => ["bands-322-v1", "bands-421-v1"],
    };
    let version = match plan.role {
        Role::Primary => versions[0],
        Role::Challenger => versions[1],
        Role::Baseline => "uniform-v1",
    };
    let base = format!("{game}-{version}");
    if plan.form == Form::Single && plan.version == base {
        single_order(game, &plan.play, plan.role, version)
    } else if plan.form != Form::Single && plan.version == format!("{base}-{}-v1", plan.form.code())
    {
        super::forms::selection_order(
            game,
            plan.role,
            plan.ticket_reasons.first().map(String::as_str),
        )
    } else {
        vec![]
    }
}

pub fn single_order(game: Game, play: &str, role: Role, version: &str) -> Vec<String> {
    if role == Role::Baseline {
        return [
            "用彩种、期次、玩法和策略生成固定抽样种子。",
            "从该玩法合法的单式空间均匀抽样。保留首次抽到的组合，重复组合跳过。",
            "按抽样先后取足所需注数。",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
    }
    if game == Game::Fc3d && version == super::fc3d::FOLLOW_VERSION {
        return vec![
            "枚举本玩法全部合法组合。直选按位，组选按数字及重复次数。".into(),
            super::fc3d::follow_rule(play == "direct"),
            "按组合得分从高到低取前几名，得分相同按期次种子确定先后。".into(),
        ];
    }
    let challenger = role == Role::Challenger;
    if game == Game::Ssq && matches!(version, super::ssq::VERSION | super::ssq::SHORT_VERSION) {
        let mut rules = super::ssq::red_rules(version == super::ssq::VERSION);
        rules.push("取前 24 红，每 4 注用完一轮。首轮按名次分成 4 组，后两轮按列轮换，任意两注最多重合 2 红。".into());
        rules.push("按期次种子不放回抽取蓝球，前 8 注和后 4 注各按升序分配。".into());
        return rules;
    }
    let rules: &[&str] = match game {
        Game::Ssq if version.ends_with("prefix-v2") => &[
            if challenger {
                "取近 30 期出现次数最高的 24 个红球，同次数按期次种子排序。"
            } else {
                "取近 30 期出现次数最高的 18 个红球，同次数按期次种子排序。"
            },
            "每注在池中抽 256 组红球，取此前使用次数平方和最小的一组，同分取先抽到的。",
            "沿用 8 注档的前几注，超过 8 注后再从剩余蓝球中抽取。两段各按蓝球升序分配。",
        ],
        Game::Ssq => &[
            "红球按近 30 期出现次数从高到低排列，同次数由期次种子确定先后。",
            if challenger {
                "红球池取前 min(6＋3×注数，24) 名。"
            } else {
                "红球池取前 min(6＋2×注数，18) 名。"
            },
            "每注在池中抽 256 组红球候选，比较六个红球此前入选次数平方之和，越低越优先。同分取先抽到的。",
            "蓝球不放回抽取，抽出的蓝球按号码从小到大分给各注。",
        ],
        Game::Dlt => &[
            "按期次种子抽 512 组合法 5＋2，去掉重复候选。每选一注就用已选票组重新评估余下候选。",
            if challenger {
                "依次比较新增前后区搭配数多、前区新号码对数多、与任一已选注的最大重叠数少。"
            } else {
                "依次比较与任一已选注的最大重叠数少、前区新号码对数多、前后区新增搭配数多。"
            },
            "两区重叠分别计数再相加。前区号码对从同一注的前区任选两球，前后区搭配各取一球。",
            if matches!(
                version,
                dlt::OVERLAP | dlt::OVERLAP_ADD | dlt::JOINT | dlt::JOINT_ADD
            ) {
                "全同分时，优先取按期次种子最先抽到的候选。"
            } else {
                "全同分时前区再后区逐号比较，较大的组合优先。"
            },
        ],
        Game::Fc3d => &[
            "枚举本玩法全部合法组合。直选按位，组选按数字及重复次数。",
            if play == "direct" {
                "统计近 36 期百、十、个位各自的数字频次，把候选三个位置对应的频次相加。"
            } else {
                "统计近 36 期全部位置的数字频次，候选有重号时，该数字的频次计两次。"
            },
            if challenger {
                "总分＝数字频次和＋2×历史同和值次数，按总分从高到低取前几名。"
            } else {
                "总分＝数字频次和，按总分从高到低取前几名。"
            },
            "总分相同按期次种子确定先后。",
        ],
        Game::Kl8 if version == super::kl8::PROGRESSIVE_VERSION => &[
            "按选十抽 400 组并去重。依次优先新增覆盖多、最大重叠少、重复号码对少的候选，同分取最先抽到的一组。用未覆盖的号码替换重复号，使前 8 注覆盖 01–80。",
            "按期次打乱每注的取号顺序。选三取前三个，选四再加第四个，依次到选十。票面按升序显示，展开单注可查取号顺序。",
            "第 9 至 12 注从前 8 注分列取号，优先补齐本玩法还未覆盖的号码。各玩法按实际票面计算覆盖和重叠。",
        ],
        Game::Kl8 if version == super::kl8::COVERAGE_VERSION => &[
            "从 01–80 按所选注宽抽 400 组并去重。优先新增覆盖多、与已选注最大重叠少、重复号码对少的候选，同分取最先抽到的一组。",
            "候选中仍有重复号且还有未用号码时，按期次种子抽取重复号，用未用号码逐个替换，直到本注没有重复号或 80 个号全部覆盖。",
            "每注的新增覆盖、最大重叠和重复号码对按替换后的实际票面计算。",
        ],
        Game::Kl8 => &[
            "从 01–80 按所选注宽抽 400 组，去掉重复候选。每选一注就重新统计已覆盖号码和号码对。",
            if challenger {
                "依次比较重复号码对少、与任一已选注的最大重叠少、新覆盖号码多。"
            } else {
                "依次比较新覆盖号码多、与任一已选注的最大重叠少、重复号码对少。"
            },
            if matches!(
                version,
                "coverage-sample-ties-v1" | super::kl8::PAIRS_VERSION
            ) {
                "号码对指同一注中任选两个号码。全同分时，优先取按期次种子最先抽到的候选。"
            } else {
                "号码对指同一注中任选两个号码。全同分时逐号比较，较大的组合优先。"
            },
        ],
        Game::Pl3 => &[
            "从最近符合玩法形态的最多 24 期开奖取和值中位数，样本为偶数时取靠上的中间值，没有样本时用 13。",
            "基础排序依次比较和值与参考值的绝对差从小到大、跨度从大到小、期次种子顺序。跨度是最大数字减最小数字。",
            if challenger {
                "每选一注，优先选其和值在此前票组中出现次数最少的候选，再按基础排序，同一组合只选一次。"
            } else {
                "按基础排序取前几名，同一组合只选一次。"
            },
        ],
        Game::Pl5 => &[
            if challenger {
                "分别按近 25 期万、千、百、十、个位遗漏从长到短排序。样本内没出现按样本长度计。"
            } else {
                "分别按近 25 期万、千、百、十、个位每个数字的出现次数从多到少排序。"
            },
            "各位置同分由期次种子确定先后。",
            "前 10 注各位从第 1 名起按步长 1、3、7、9、1 循环取名次，超过第 10 名从头绕回。第 11 注起千、百、十、个位分别再错开 1、2、3、4 名。",
        ],
        Game::Qxc => &[
            "按期次种子抽 480 组候选并去重，前六位各为 0–9，第七位为 0–14，每选一注就按已选票组重新比较。",
            if challenger {
                "依次比较前六位新增的同位数字多、与任一已选注的前六位最大同位重复少、末位使用次数少。"
            } else {
                "依次比较末位使用次数少、与任一已选注的前六位最大同位重复少、前六位新增的同位数字多。"
            },
            if matches!(version, qxc::FRONT | qxc::LAST) {
                "全同分时，优先取按期次种子最先抽到的候选。"
            } else {
                "全同分先比较前六位，再比较第七位，逐位较大的组合优先。"
            },
        ],
        Game::Qlc => &[
            if challenger {
                "把 01–30 分成三个十号段，每注按 4＋2＋1 轮换取号，4 个的号码段每注向后轮换一段。"
            } else {
                "把 01–30 分成三个十号段，每注按 3＋2＋2 轮换取号，3 个的号码段每注向后轮换一段。"
            },
            "每注按该注的分段配额抽 240 组候选，跳过已选过的组合。",
            "先比较候选各号码此前入选次数之和，越小越优先。再比较与任一已选注的最大重叠，越小越优先。仍同分取先抽到的。",
        ],
    };
    rules.iter().map(|rule| (*rule).to_owned()).collect()
}

pub fn append_coverage(plan: &Plan, draw: &Draw, diagnoses: &mut Vec<Diagnosis>) {
    if !plan.trace.sampled.is_empty() {
        let full = |ticket: &crate::domain::Ticket| {
            let outcome = settle_ticket(draw.game, &plan.play, ticket, draw);
            outcome.main == ticket.main.len() && outcome.extra == ticket.extra.len()
        };
        if !plan.tickets.iter().any(full) {
            let matches = plan
                .trace
                .sampled
                .iter()
                .filter(|ticket| full(ticket))
                .count();
            let target = if draw.game == Game::Kl8 {
                "所选号码全部开出"
            } else {
                "全部开奖号码同注对上"
            };
            let (stage, detail) = if matches == 0 {
                (
                    "全中组合未抽到",
                    format!(
                        "已保存的 {} 个抽样候选中，达到「{target}」的有 0 注。",
                        plan.trace.sampled.len()
                    ),
                )
            } else {
                (
                    "全中候选未组票",
                    format!(
                        "抽样阶段有 {matches} 注达到「{target}」，最终 {} 注在逐注覆盖和重叠比较中选了其他候选。",
                        plan.tickets.len()
                    ),
                )
            };
            diagnoses.push(Diagnosis::new(None, stage, detail));
        }
    }

    if matches!(draw.game, Game::Ssq | Game::Dlt) {
        let covers = |values: &[u8], extra: bool| {
            values.iter().all(|number| {
                plan.tickets.iter().any(|ticket| {
                    (if extra { &ticket.extra } else { &ticket.main }).contains(number)
                })
            })
        };
        if covers(&draw.main, false)
            && covers(&draw.extra, true)
            && !plan
                .tickets
                .iter()
                .any(|ticket| ticket.main == draw.main && ticket.extra == draw.extra)
        {
            diagnoses.push(Diagnosis::new(
                None,
                "两区命中未在同一注",
                "两区号码在整个票组都出现过。按单注核对，实际没有任何一注同时包含两区的全部开奖号码。",
            ));
        }
    }
}

pub fn sample_note(plan: &Plan, number: u8, extra: bool) -> String {
    if plan.trace.sampled.is_empty() {
        return String::new();
    }
    let count = plan
        .trace
        .sampled
        .iter()
        .filter(|ticket| (if extra { &ticket.extra } else { &ticket.main }).contains(&number))
        .count();
    if count == 0 {
        "该号码没有进入初始抽样候选。".into()
    } else {
        format!("初始有 {count} 个候选含该号码，逐注比较后未选入票组。")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Form, Ticket},
        games::{Request, forms::generate_form},
    };

    #[test]
    fn sampled_diagnosis_separates_missing_candidate_from_not_selected() -> anyhow::Result<()> {
        let game = Game::Dlt;
        let plan = generate_form(
            &Request {
                game,
                issue: "26138",
                play: "standard",
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: &[],
            },
            Form::Single,
        )?;
        let candidate = plan
            .trace
            .sampled
            .iter()
            .find(|ticket| !plan.tickets.contains(ticket))
            .unwrap();
        let mut draw = Draw {
            game,
            issue: "26138".into(),
            date: "2026-12-01".parse()?,
            main: candidate.main.clone(),
            extra: candidate.extra.clone(),
            special: None,
            prizes: Default::default(),
            pool: None,
            source: String::new(),
        };
        assert!(
            super::super::diagnose(&plan, &draw)
                .iter()
                .any(|row| row.stage == "全中候选未组票")
        );
        let missing = (6..=35)
            .map(|last| Ticket::new(vec![1, 2, 3, 4, last], vec![1, 2]))
            .find(|ticket| !plan.trace.sampled.contains(ticket))
            .unwrap();
        draw.main = missing.main;
        draw.extra = missing.extra;
        assert!(
            super::super::diagnose(&plan, &draw)
                .iter()
                .any(|row| row.stage == "全中组合未抽到")
        );
        assert_eq!(
            plan.trace.sampled.len(),
            plan.trace.candidate_count.unwrap()
        );
        Ok(())
    }

    #[test]
    fn compound_evidence_preserves_real_bankers_and_source_order() -> anyhow::Result<()> {
        let game = Game::Ssq;
        let plan = generate_form(
            &Request {
                game,
                issue: "2026138",
                play: "standard",
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: &[],
            },
            Form::DantuoBoth,
        )?;
        let structure = plan.structure.as_ref().unwrap();
        let reference = &plan.trace.pool_evidence[0];
        assert_eq!(reference.reference.len(), 33);
        assert_eq!(
            reference.picks.len(),
            structure.zones[0].fixed.len() + structure.zones[0].pool.len()
        );
        assert!(
            reference
                .picks
                .iter()
                .filter(|pick| pick.banker)
                .all(|pick| {
                    structure.zones[0].fixed.contains(&pick.number)
                        && pick.source.contains("红球第")
                })
        );
        assert!(plan.trace.sampled.is_empty());
        Ok(())
    }
}
