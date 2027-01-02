use super::{Request, add_spread_diagnosis, generate, position_diagnoses};
use crate::domain::{
    BankerHits, Diagnosis, Draw, Form, Game, NumberZone, Plan, PoolEvidence, PoolPick, Role,
    StructureKind, Ticket, TicketStructure, Trace,
};
use std::collections::{BTreeMap, BTreeSet};

mod banker_rank;
pub(crate) mod banker_trial;
mod fc3d_pool;
mod kl8_lottery;
mod kl8_pool;
pub use kl8_lottery::HISTORY as KL8_HISTORY;
pub mod manual;
pub mod sizing;
mod ssq_pool;

pub const MAX_RECOMMENDED_COST: u64 = 100_000;
pub const STRUCTURED_VERSION: &str = "-pool-v2";

// Manual entry and settlement still support every legal form, including old archives.
pub fn recommendation_block(game: Game, play: &str, form: Form) -> Option<&'static str> {
    if !form.is_dantuo() {
        return None;
    }
    match game {
        Game::Fc3d | Game::Pl3 => {
            Some("该玩法中奖需要匹配全部数字。胆码全不中时无法中奖，因此不推荐胆拖。")
        }
        Game::Kl8 if play == "pick2" => {
            Some("选二必须命中两个号码。胆码全不中时无法中奖，因此不推荐胆拖。")
        }
        _ => None,
    }
}

// Leave enough non-banker slots in EACH expanded line to reach a positive-hit prize.
// The back zone of DLT always has exactly one banker when banked.
fn banker_rule(game: Game, form: Form, width: usize) -> (usize, String) {
    match game {
        Game::Ssq => (5, "红球胆码全不中时，命中蓝球仍可中奖。".into()),
        Game::Dlt if form == Form::DantuoFront => {
            (4, "前区胆码全不中时，命中两个后区号码仍可中奖。".into())
        }
        Game::Dlt if form == Form::DantuoBack => {
            (0, "后区胆码未中时，命中三个前区号码仍可中奖。".into())
        }
        Game::Dlt => (
            3,
            "两区胆码全不中时，同一注命中前区两个拖码和后区一个拖码仍可中奖。".into(),
        ),
        Game::Qlc => (
            3,
            "胆码全不中时，同一注有四个拖码命中基本号码仍可中奖。".into(),
        ),
        Game::Kl8 => {
            let hits = super::kl8::minimum_positive_hits(width);
            (
                width - hits,
                format!("胆码全不中时，同一注命中 {hits} 个拖码仍可中奖。"),
            )
        }
        _ => unreachable!("only recommended banker forms have a prize path"),
    }
}

pub fn options(game: Game, play: &str) -> Vec<(Form, &'static str)> {
    use Form::*;
    let mut choices = vec![(Single, "单式")];
    let extra: &[_] = match game {
        Game::Ssq => &[
            (MultipleFront, "红球复式"),
            (MultipleBack, "蓝球复式"),
            (MultipleBoth, "全复式"),
            (Dantuo, "单式胆拖"),
            (DantuoBoth, "复式胆拖"),
        ],
        Game::Dlt => &[
            (MultipleFront, "前区复式"),
            (MultipleBack, "后区复式"),
            (MultipleBoth, "双区复式"),
            (DantuoFront, "前区胆拖"),
            (DantuoBack, "后区胆拖"),
            (DantuoBoth, "双区胆拖"),
        ],
        Game::Fc3d if play == "direct" => {
            &[(Multiple, "单选定位复式"), (Dantuo, "单选全胆拖（广东）")]
        }
        Game::Fc3d => &[(Multiple, "组选复式"), (Dantuo, "组选胆拖（广东）")],
        Game::Pl3 if play == "direct" => &[(Multiple, "直选定位复式")],
        Game::Pl3 => &[(Multiple, "组选复式"), (Dantuo, "组选胆拖")],
        Game::Pl5 => &[(Multiple, "直选定位复式")],
        Game::Qxc => &[
            (MultipleFront, "前六位复式"),
            (MultipleBack, "末位复式"),
            (MultipleBoth, "全复式"),
        ],
        Game::Kl8 if play == "pick1" => &[(Multiple, "复式")],
        Game::Kl8 | Game::Qlc => &[(Multiple, "复式"), (Dantuo, "胆拖")],
    };
    choices.extend_from_slice(extra);
    choices
}

#[derive(Clone, Copy)]
enum Field {
    Main,
    Extra,
    Position(usize),
}

#[derive(Clone, Copy)]
struct ZoneSpec {
    label: &'static str,
    field: Field,
    min: u8,
    max: u8,
    total: usize,
    fixed: usize,
    take: usize,
}

fn set(
    label: &'static str,
    field: Field,
    max: u8,
    width: usize,
    total: usize,
    fixed: usize,
) -> ZoneSpec {
    ZoneSpec {
        label,
        field,
        min: 1,
        max,
        total,
        fixed,
        take: width - fixed,
    }
}

fn positions(main: &[usize], last: Option<usize>) -> Vec<ZoneSpec> {
    let labels = match main.len() {
        3 => &["百位", "十位", "个位"][..],
        5 => &["万位", "千位", "百位", "十位", "个位"],
        _ => &["第1位", "第2位", "第3位", "第4位", "第5位", "第6位"],
    };
    let mut specs: Vec<_> = main
        .iter()
        .zip(labels)
        .enumerate()
        .map(|(i, (&total, &label))| ZoneSpec {
            label,
            field: Field::Position(i),
            min: 0,
            max: 9,
            total,
            fixed: 0,
            take: 1,
        })
        .collect();
    if let Some(total) = last {
        specs.push(ZoneSpec {
            label: "第7位",
            field: Field::Extra,
            min: 0,
            max: 14,
            total,
            fixed: 0,
            take: 1,
        });
    }
    specs
}

fn template(game: Game, play: &str, form: Form) -> (StructureKind, Vec<ZoneSpec>) {
    use Form::*;
    use StructureKind::*;

    match game {
        Game::Ssq => {
            let red_total = if form == MultipleBack { 6 } else { 7 };
            let blue_total = if matches!(form, MultipleBack | MultipleBoth | DantuoBoth) {
                2
            } else {
                1
            };
            let red_fixed = if matches!(form, Dantuo | DantuoBoth) {
                3
            } else {
                0
            };
            (
                Sets,
                vec![
                    set("红球", Field::Main, 33, 6, red_total, red_fixed),
                    set("蓝球", Field::Extra, 16, 1, blue_total, 0),
                ],
            )
        }
        Game::Dlt => {
            let front_total = if matches!(form, MultipleBack | DantuoBack) {
                5
            } else {
                6
            };
            let back_total = if matches!(form, MultipleFront | DantuoFront) {
                2
            } else {
                3
            };
            let front_fixed = if matches!(form, DantuoFront | DantuoBoth) {
                3
            } else {
                0
            };
            let back_fixed = usize::from(matches!(form, DantuoBack | DantuoBoth));
            (
                Sets,
                vec![
                    set("前区", Field::Main, 35, 5, front_total, front_fixed),
                    set("后区", Field::Extra, 12, 2, back_total, back_fixed),
                ],
            )
        }
        Game::Kl8 | Game::Qlc => {
            let (width, max) = if game == Game::Kl8 {
                (play[4..].parse().unwrap(), 80)
            } else {
                (7, 30)
            };
            let fixed = if form == Dantuo {
                // Pick two remains available for manual entry with one banker.
                banker_rule(game, form, width).0.clamp(1, 3)
            } else {
                0
            };
            (
                Sets,
                vec![set("号码", Field::Main, max, width, width + 1, fixed)],
            )
        }
        Game::Fc3d | Game::Pl3 if play != "direct" => {
            let (kind, width) = if play == "group3" {
                (Group3, 2)
            } else {
                (Group6, 3)
            };
            let fixed = usize::from(form == Dantuo);
            (
                kind,
                vec![ZoneSpec {
                    label: "组选号码",
                    field: Field::Main,
                    min: 0,
                    max: 9,
                    total: width + 1,
                    fixed,
                    take: width - fixed,
                }],
            )
        }
        Game::Fc3d if form == Dantuo => (
            OrderedDantuo,
            vec![ZoneSpec {
                label: "单选号码",
                field: Field::Main,
                min: 0,
                max: 9,
                total: 3,
                fixed: 1,
                take: 0,
            }],
        ),
        Game::Fc3d | Game::Pl3 => (Positions, positions(&[2, 2, 2], None)),
        Game::Pl5 => (Positions, positions(&[2, 2, 2, 1, 1], None)),
        Game::Qxc => {
            let main = if form == MultipleBack {
                [1; 6]
            } else {
                [2, 2, 1, 1, 1, 1]
            };
            let last = if form == MultipleFront { 1 } else { 2 };
            (Positions, positions(&main, Some(last)))
        }
    }
}

/// Bankers and pools picked for a strategy that scores every ticket.
struct Selected {
    zones: Vec<NumberZone>,
    evidence: Vec<PoolEvidence>,
    /// Summed strategy score of the expanded tickets.
    total: usize,
}

pub fn generate_form(request: &Request<'_>, form: Form) -> anyhow::Result<Plan> {
    let label = options(request.game, request.play)
        .into_iter()
        .find_map(|(id, label)| (id == form).then_some(label))
        .ok_or_else(|| anyhow::anyhow!("这个玩法不支持所选票型"))?;
    if form == Form::Single {
        return generate(request);
    }
    let (kind, specs) = template(request.game, request.play, form);
    generate_structured(request, form, label, kind, specs, None)
}

pub fn generate_sized(
    request: &Request<'_>,
    selection: &sizing::Selection,
    mode: SizingMode<'_>,
) -> anyhow::Result<Plan> {
    generate_structured(
        request,
        selection.form,
        selection.label,
        selection.kind,
        selection.specs.clone(),
        Some((&selection.key, mode)),
    )
}

#[derive(Clone, Copy)]
pub enum SizingMode<'a> {
    Custom,
    Budget,
    Adaptive {
        reasons: &'a [String],
        extra_budget: bool,
    },
}

fn reference_plan(request: &Request<'_>) -> anyhow::Result<Plan> {
    let reference = Request {
        count: sizing::adaptive::REFERENCE_TICKETS,
        ..*request
    };
    match reference.game {
        Game::Kl8 if reference.role == Role::Primary => {
            reference.validate()?;
            Ok(super::kl8::generate_reference(&reference))
        }
        Game::Fc3d | Game::Ssq if reference.role != Role::Baseline => {
            reference.validate()?;
            Ok(if reference.game == Game::Fc3d {
                super::fc3d::generate_reference(&reference)
            } else {
                super::ssq::generate_reference(&reference)
            })
        }
        _ => generate(&reference),
    }
}

fn generate_structured(
    request: &Request<'_>,
    form: Form,
    label: &'static str,
    kind: StructureKind,
    specs: Vec<ZoneSpec>,
    sizing: Option<(&str, SizingMode<'_>)>,
) -> anyhow::Result<Plan> {
    use sizing::adaptive;

    if let Some(reason) = recommendation_block(request.game, request.play, form) {
        anyhow::bail!(reason);
    }
    let banker_note = if form.is_dantuo() {
        let main = specs[0];
        let (limit, note) = banker_rule(request.game, form, main.fixed + main.take);
        anyhow::ensure!(main.fixed <= limit, "胆码过多。{note}");
        Some(note)
    } else {
        None
    };
    let automatic = matches!(sizing, Some((_, SizingMode::Adaptive { .. })));
    let scored = matches!(request.game, Game::Fc3d | Game::Ssq) && request.role != Role::Baseline;
    let kl8 = request.game == Game::Kl8;
    let paired = kl8 && request.role != Role::Baseline;
    let mut lottery_steps = None;
    let mut kl8_exclusion = None;
    let best_mean = kl8.then(|| kl8_pool::mean_best(specs[0]));
    let seeded_pool =
        kind == StructureKind::Sets && !scored && !kl8 && request.role != Role::Baseline;
    let mut plan = if kl8 {
        kl8_pool::plan(request, form)?
    } else {
        reference_plan(request)?
    };
    let mut rng = request.rng(form.code());
    let mut pool_evidence = Vec::new();
    let mut total_score = None;
    let mut ranking_note = None;
    let banker_ranking = banker_rank::Rule::for_pool(request, &specs);
    let zones: Vec<_> = if scored {
        let selected = if request.game == Game::Fc3d {
            fc3d_pool::select(request, &plan, kind, &specs)
        } else {
            let scores = super::ssq::scores(request);
            let selected = ssq_pool::select(request, &specs, &scores);
            ranking_note = scores.note;
            selected
        };
        pool_evidence = selected.evidence;
        total_score = Some(selected.total);
        selected.zones
    } else {
        specs
            .iter()
            .copied()
            .map(|spec| {
                let mut values = Vec::new();
                let mut sources = BTreeMap::new();
                let mut add = |number, source: &str| {
                    if (spec.min..=spec.max).contains(&number) && !sources.contains_key(&number) {
                        values.push(number);
                        sources.insert(number, source.to_owned());
                    }
                };

                let mut capped = Vec::new();
                if paired {
                    let order = if request.role == Role::Primary {
                        let selected = kl8_lottery::select(request.history, spec);
                        capped = selected.capped;
                        kl8_exclusion = selected.skipped_banker;
                        lottery_steps = Some(selected.steps);
                        selected.order
                    } else {
                        kl8_pool::challenger_order(request, &plan, form, &spec)
                    };
                    for (number, source) in order {
                        add(number, &source);
                    }
                } else if seeded_pool {
                    for (number, source) in adaptive::pool_order(request, &plan, &spec, automatic) {
                        add(number, &source);
                    }
                } else if request.role != Role::Baseline {
                    for (i, ticket) in plan.tickets.iter().enumerate() {
                        let source = format!("首次出现在策略参考第 {} 注", i + 1);
                        match spec.field {
                            Field::Main => {
                                ticket.main.iter().copied().for_each(|n| add(n, &source))
                            }
                            Field::Extra => {
                                ticket.extra.iter().copied().for_each(|n| add(n, &source))
                            }
                            Field::Position(i) => add(ticket.main[i], &source),
                        }
                    }
                }
                let mut reference = values.clone();
                if !paired {
                    let mut rest: Vec<_> = (spec.min..=spec.max).map(|n| (rng.next(), n)).collect();
                    rest.sort_unstable();
                    let source = if request.role == Role::Baseline {
                        "由期次种子抽取"
                    } else {
                        "参考号码不足，由期次种子补位"
                    };
                    for (_, number) in rest {
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            sources.entry(number)
                        {
                            values.push(number);
                            entry.insert(source.to_owned());
                        }
                    }
                }
                values.truncate(spec.total);
                if let Some(rule) = banker_ranking
                    && spec.fixed > 0
                {
                    rule.assign(request.history, spec, &mut values, &mut sources);
                    reference.splice(..spec.total.min(reference.len()), values.iter().copied());
                }
                let mut pool = values.split_off(spec.fixed);
                let picks = values
                    .iter()
                    .map(|&number| (number, true))
                    .chain(pool.iter().map(|&number| (number, false)))
                    .map(|(number, banker)| PoolPick {
                        number,
                        banker,
                        source: sources[&number].clone(),
                    })
                    .collect();
                pool_evidence.push(PoolEvidence {
                    label: spec.label.into(),
                    picks,
                    reference,
                    capped,
                });
                values.sort_unstable();
                pool.sort_unstable();
                Ok(NumberZone {
                    label: spec.label.into(),
                    fixed: values,
                    pool,
                    take: spec.take,
                })
            })
            .collect::<anyhow::Result<_>>()?
    };
    let structure = TicketStructure {
        label: label.into(),
        kind,
        zones,
    };
    let tickets = expand(request.game, &structure);
    let count = tickets.len();
    let each = super::unit_cost(request.game, request.play);
    anyhow::ensure!(
        count as u64 * each <= MAX_RECOMMENDED_COST,
        "单票成本上限为 {} 元。",
        MAX_RECOMMENDED_COST / 100
    );
    let mut reasons = vec![format!(
        "按{label}规则完整展开 {count} 注，按每注 {} 元计算模拟成本。",
        each / 100
    )];
    reasons.extend(banker_note);
    reasons.extend(ranking_note);
    if let Some((_, mode)) = sizing {
        match mode {
            SizingMode::Custom => {
                reasons.push("按你指定的胆码、拖码或各位置的号码个数生成。".into())
            }
            SizingMode::Budget => reasons.push("按预设的号码个数组票，各策略采用相同规格。".into()),
            SizingMode::Adaptive {
                reasons: decision, ..
            } => reasons.extend_from_slice(decision),
        }
    }
    if request.role == Role::Baseline {
        plan.name = "同票型随机对照".into();
        reasons.push("在各号码区或数字位置内均匀选取号码，使用相同票型和注数。".into());
    } else if let Some(mean) = best_mean {
        reasons.push(format!("每期取展开后命中最多的一注。按 80 个号中均匀开出 20 个计算，本规格的单注最高命中数平均为 {mean:.3} 个。"));
    } else if let Some(total) = total_score {
        let scoring = if request.game == Game::Ssq {
            "给每个红球和蓝球计分，单注得分是所含号码得分之和"
        } else {
            "给全部合法组合计分"
        };
        reasons.push(format!(
            "按「{}」{scoring}。同规格的全部号码搭配中，这一组展开后的 {count} 注合计 {total} 分，为最高。",
            plan.name
        ));
    } else {
        reasons.push(if automatic {
            format!("先按「{}」生成 12 注作为选号参考。", plan.name)
        } else {
            format!(
                "先按「{}」生成 12 注作为选号参考，再按原候选顺序取各区号码。",
                plan.name
            )
        });
        if sizing.is_some() {
            reasons.push("策略候选数量不足时，按期次固定的顺序补足号码。".into());
        }
        if banker_ranking.is_none() && structure.zones.iter().any(|zone| !zone.fixed.is_empty()) {
            reasons.push(if automatic {
                "优先用本策略排名靠前的号码做胆码，拖码按原策略组票顺序补足。".into()
            } else {
                "按选号顺序取胆码和拖码。每注均保留胆码，拖码按玩法组成其余号码。".into()
            });
        }
    }
    let ticket_reason = match kind {
        StructureKind::Positions => "从每个对应位置取一个数字，顺序与原位置一致。",
        StructureKind::Group3 => "选出的两个不同数字各轮流作为重号，形成两注组选3。",
        StructureKind::Group6 => "从号码池选出三个不同的数字组成一注组选6。",
        StructureKind::OrderedDantuo => anyhow::bail!("单选全胆拖仅供手工算奖。"),
        StructureKind::Sets if form.is_dantuo() => {
            "每注均包含对应区的胆码，其余号码按各区规则选取。"
        }
        StructureKind::Sets => "从各区号码池中按规则选取号码，完整展开所有组合。",
    };

    plan.form = form;
    plan.structure = Some(structure);
    plan.extra_budget = matches!(
        sizing,
        Some((
            _,
            SizingMode::Budget
                | SizingMode::Adaptive {
                    extra_budget: true,
                    ..
                }
        ))
    );
    if let Some(rule) = banker_ranking {
        plan.version.push_str(rule.version());
        if !kl8 {
            plan.trace.sample_size = Some(banker_rank::Rule::sample(request.history.len()));
        }
        reasons.push(rule.explanation(request.history.len()));
    }
    if automatic && request.game == Game::Ssq {
        plan.version.push_str("-four-red-v1");
    }
    plan.version = match sizing {
        Some((key, SizingMode::Custom)) => {
            format!("{}-{}-custom-{key}", plan.version, form.code())
        }
        Some((key, SizingMode::Budget)) => {
            format!("{}-{}-budget-{key}", plan.version, form.code())
        }
        Some((_, SizingMode::Adaptive { .. })) => {
            format!("{}-{}-adaptive", plan.version, form.code())
        }
        None => format!("{}-{}", plan.version, form.code()),
    };
    if seeded_pool || (paired && request.role == Role::Challenger) {
        plan.version.push_str("-seeded");
    }
    plan.version.push_str(STRUCTURED_VERSION);
    plan.tickets = tickets;
    plan.cost = count as u64 * each;
    plan.reasons = reasons;
    plan.ticket_reasons = vec![ticket_reason.into(); count];
    let mut order = match request.game {
        Game::Kl8 => {
            if let Some(mut steps) = lottery_steps {
                steps.push(ticket_reason.into());
                steps
            } else {
                kl8_pool::selection_order(request.role, form, ticket_reason)
            }
        }
        Game::Fc3d if scored => fc3d_pool::selection_order(request, automatic, ticket_reason),
        Game::Ssq if scored => ssq_pool::selection_order(request, automatic, ticket_reason),
        Game::Dlt | Game::Qlc if banker_ranking.is_some() => {
            let reference = if automatic {
                "用 12 注策略参考票圈定号码池。先按参考票频次选初始胆码，同频按首次出现次序排列，再补足拖码。"
            } else {
                "用 12 注策略参考票圈定号码池，按号码首次出现次序入池。"
            };
            vec![
                reference.into(),
                "同区去重，参考号码不足时按期次种子补位。".into(),
                ticket_reason.into(),
            ]
        }
        _ => selection_order(request.game, request.role, Some(ticket_reason)),
    };
    if matches!(request.game, Game::Dlt | Game::Qxc) && request.role != Role::Baseline {
        order.insert(1, "参考票同分时，优先取按期次种子最先抽到的候选。".into());
    }
    if automatic && kl8 {
        order.insert(0, kl8_pool::SHAPE_RULE.into());
    } else if automatic && matches!(request.game, Game::Fc3d | Game::Ssq) {
        if request.role == Role::Baseline {
            let rule = if request.game == Game::Fc3d {
                fc3d_pool::SHAPE_RULE
            } else {
                ssq_pool::SHAPE_RULE
            };
            order.insert(0, rule.into());
        }
    } else if automatic {
        if request.role != Role::Baseline && banker_ranking.is_none() {
            order[0] = "取本策略参考票中频次靠前的号码做胆码。同频按首次出现次序排列。拖码沿用参考票入选次序。".into();
        }
        order.insert(
            0,
            "在相同注数下，比较主策略的胆码分界，定下各区的胆码和拖码个数。".into(),
        );
    }
    if banker_ranking.is_some() {
        order.insert(order.len()-1, "保持号码池和胆码数不变，按上述取胆规则确定最终胆码。同分沿用初选顺序，其余号码作拖码。".into());
    }
    if seeded_pool {
        order.insert(
            1,
            "同一注参考票中首次出现的号码，按期次种子确定先后。".into(),
        );
    }
    plan.trace = Trace {
        banker_trial: banker_trial::measure(request, &specs, &pool_evidence, kl8_exclusion),
        expected_best_main: best_mean,
        selection_order: order,
        sample_size: plan.trace.sample_size,
        pool_evidence,
        ..Trace::default()
    };
    Ok(plan)
}

pub(super) fn selection_order(game: Game, role: Role, ticket_reason: Option<&str>) -> Vec<String> {
    let mut order = if role == Role::Baseline {
        vec!["按各号码区或位置的合法号码范围，用期次种子打乱顺序。".into()]
    } else {
        vec![
            if game == Game::Ssq {
                "先按双色球策略生成 12 注参考票。红球区按完整频次榜取号，蓝球区按参考票的入选次序取号。".into()
            } else {
                "先生成 12 注策略参考票。各区或位置按参考票的入选次序，读取其中首次出现的号码。"
                    .into()
            },
            "同区去重，参考号码不足时按期次种子补位。".into(),
        ]
    };
    order.push(
        "各号码区取到所需个数。胆拖把前几个划为胆码，其余作为拖码。复式保留对应区或位置的号码。"
            .into(),
    );
    order.extend(ticket_reason.map(str::to_owned));
    order
}

fn expand(game: Game, structure: &TicketStructure) -> Vec<Ticket> {
    use StructureKind::*;
    let zone = &structure.zones[0];
    match structure.kind {
        Sets => {
            let main = group(zone);
            let extra = structure.zones.get(1).map_or_else(|| vec![vec![]], group);
            main.into_iter()
                .flat_map(|front| {
                    extra
                        .iter()
                        .map(move |back| Ticket::new(front.clone(), back.clone()))
                })
                .collect()
        }
        Positions => cartesian(structure.zones.iter().map(|zone| zone.pool.as_slice()))
            .into_iter()
            .map(|mut digits| {
                let extra = if game == Game::Qxc {
                    digits.split_off(6)
                } else {
                    vec![]
                };
                Ticket::new(digits, extra)
            })
            .collect(),
        Group3 if zone.fixed.len() == 2 && zone.fixed[0] == zone.fixed[1] => zone
            .pool
            .iter()
            .map(|&other| {
                let mut digits = vec![zone.fixed[0], zone.fixed[0], other];
                digits.sort_unstable();
                Ticket::new(digits, vec![])
            })
            .collect(),
        Group3 => group(zone)
            .into_iter()
            .flat_map(|pair| {
                [
                    Ticket::new(vec![pair[0], pair[0], pair[1]], vec![]),
                    Ticket::new(vec![pair[0], pair[1], pair[1]], vec![]),
                ]
            })
            .collect(),
        Group6 => group(zone)
            .into_iter()
            .map(|digits| Ticket::new(digits, vec![]))
            .collect(),
        OrderedDantuo => {
            let mut seen = BTreeSet::new();
            let allowed: Vec<_> = zone
                .fixed
                .iter()
                .chain(&zone.pool)
                .copied()
                .filter(|&n| seen.insert(n))
                .collect();
            cartesian(std::iter::repeat_n(allowed.as_slice(), 3))
                .into_iter()
                .filter(|digits| {
                    zone.fixed.iter().enumerate().all(|(i, banker)| {
                        digits.iter().filter(|n| *n == banker).count()
                            > zone.fixed[..i].iter().filter(|n| *n == banker).count()
                    })
                })
                .map(|digits| Ticket::new(digits, vec![]))
                .collect()
        }
    }
}

fn group(zone: &NumberZone) -> Vec<Vec<u8>> {
    fn combinations(values: &[u8], take: usize, current: &mut Vec<u8>, rows: &mut Vec<Vec<u8>>) {
        if take == 0 {
            let mut row = current.clone();
            row.sort_unstable();
            rows.push(row);
            return;
        }
        for i in 0..=values.len().saturating_sub(take) {
            current.push(values[i]);
            combinations(&values[i + 1..], take - 1, current, rows);
            current.pop();
        }
    }
    let mut rows = Vec::new();
    if zone.take <= zone.pool.len() {
        combinations(&zone.pool, zone.take, &mut zone.fixed.clone(), &mut rows);
    }
    rows
}

fn cartesian<'a>(positions: impl Iterator<Item = &'a [u8]>) -> Vec<Vec<u8>> {
    positions.fold(vec![vec![]], |prefixes, values| {
        prefixes
            .into_iter()
            .flat_map(|prefix| {
                values.iter().map(move |&n| {
                    let mut next = prefix.clone();
                    next.push(n);
                    next
                })
            })
            .collect()
    })
}

pub fn banker_hits(structure: &TicketStructure, draw: &Draw) -> Option<BankerHits> {
    if structure.kind != StructureKind::Sets {
        return None;
    }
    let mut count = BankerHits { total: 0, hits: 0 };
    for (index, zone) in structure.zones.iter().enumerate() {
        for &number in &zone.fixed {
            count.total += 1;
            let hit = if index == 0 {
                draw.main.contains(&number)
                    || (draw.game == Game::Qlc && draw.special == Some(number))
            } else {
                draw.extra.contains(&number)
            };
            count.hits += usize::from(hit);
        }
    }
    (count.total > 0).then_some(count)
}

pub fn diagnose(plan: &Plan, draw: &Draw, structure: &TicketStructure) -> Vec<Diagnosis> {
    let included = |zone: &NumberZone, n: &u8| zone.fixed.contains(n) || zone.pool.contains(n);
    if matches!(structure.kind, StructureKind::Positions) {
        let mut missed = position_diagnoses(plan, draw);
        if let Some(last) = draw.extra.first()
            && let Some(zone) = structure.zones.get(draw.main.len())
            && !included(zone, last)
        {
            missed.push(Diagnosis::new(
                Some(*last),
                "末位未入选",
                format!(
                    "末位号码 {last} 没有进入末位号码池。{}",
                    pool_note(plan, draw.main.len(), *last)
                ),
            ));
        }
        return missed;
    }

    if matches!(
        structure.kind,
        StructureKind::Group3 | StructureKind::Group6
    ) {
        let distinct = draw.main.iter().collect::<BTreeSet<_>>().len();
        let required = if matches!(structure.kind, StructureKind::Group3) {
            2
        } else {
            3
        };
        if distinct != required {
            return vec![Diagnosis::new(
                None,
                "玩法形态不适用",
                format!("本期含 {distinct} 种不同数字，该组选要求 {required} 种。"),
            )];
        }
    }

    let mut missed = Vec::new();
    for (index, (zone, results)) in structure
        .zones
        .iter()
        .zip([&draw.main, &draw.extra])
        .enumerate()
    {
        for &number in results.iter().collect::<BTreeSet<_>>() {
            if !included(zone, &number) {
                missed.push(Diagnosis::new(
                    Some(number),
                    "号码未进入票型",
                    format!(
                        "开奖{} {number} 没有进入号码池。{}",
                        zone.label,
                        pool_note(plan, index, number)
                    ),
                ));
            }
        }
        for &banker in zone.fixed.iter().collect::<BTreeSet<_>>() {
            let required = zone.fixed.iter().filter(|&&n| n == banker).count();
            let hit = results.iter().filter(|&&n| n == banker).count()
                + usize::from(draw.game == Game::Qlc && draw.special == Some(banker));
            if hit < required {
                missed.push(Diagnosis::new(
                    Some(banker),
                    "胆码未命中",
                    format!(
                        "{}胆码 {banker} 每注要求出现 {required} 次，本期对应开奖只出现 {hit} 次。",
                        zone.label
                    ),
                ));
            }
        }
    }
    if draw.game == Game::Qlc
        && let Some(special) = draw.special
        && !included(&structure.zones[0], &special)
    {
        missed.push(Diagnosis::new(
            Some(special),
            "特别号码未覆盖",
            format!(
                "特别号码 {special:02} 未进入票型。{}",
                pool_note(plan, 0, special)
            ),
        ));
    }
    if matches!(structure.kind, StructureKind::Sets) {
        add_spread_diagnosis(&mut missed, plan, draw);
    }
    missed
}

pub(super) fn pool_note(plan: &Plan, index: usize, number: u8) -> String {
    let Some(evidence) = plan.trace.pool_evidence.get(index) else {
        return String::new();
    };
    let distinct = evidence
        .picks
        .iter()
        .map(|pick| pick.number)
        .collect::<BTreeSet<_>>()
        .len();
    if plan.role == Role::Baseline {
        return format!("本区按期次种子抽取 {} 个号码，这个号码没有抽到。", distinct);
    }
    if evidence.capped.contains(&number) {
        return "该号码出现在上期开奖，本池的上期号码名额已满。".into();
    }
    match evidence.reference.iter().position(|&n| n == number) {
        Some(index) => format!(
            "该号码在本区参考顺序排第 {}，实际只取 {} 个。",
            index + 1,
            distinct
        ),
        None => "该号码没有进入本区的参考顺序，补位也未取到。".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banker_hits_respect_zones_and_the_qlc_special_number() -> anyhow::Result<()> {
        let zone = |fixed| NumberZone {
            label: String::new(),
            fixed,
            pool: vec![],
            take: 1,
        };
        let mut structure = TicketStructure {
            kind: StructureKind::Sets,
            label: String::new(),
            zones: vec![zone(vec![1, 2]), zone(vec![3])],
        };
        let mut draw = Draw {
            game: Game::Dlt,
            issue: "26145".into(),
            date: "2026-12-19".parse()?,
            main: vec![3, 4, 5, 6, 7],
            extra: vec![1, 2],
            special: None,
            pool: None,
            source: "fixture".into(),
            prizes: Default::default(),
        };
        assert_eq!(
            banker_hits(&structure, &draw),
            Some(BankerHits { total: 3, hits: 0 })
        );
        draw.extra = vec![1, 3];
        assert_eq!(banker_hits(&structure, &draw).unwrap().hits, 1);
        structure.zones.pop();
        draw.game = Game::Qlc;
        draw.main.extend([8, 9]);
        draw.extra.clear();
        draw.special = Some(2);
        assert_eq!(
            banker_hits(&structure, &draw),
            Some(BankerHits { total: 2, hits: 1 })
        );
        Ok(())
    }

    #[test]
    fn reference_ties_are_seeded_after_frequency_and_first_appearance() -> anyhow::Result<()> {
        let request = Request {
            game: Game::Kl8,
            issue: "2026340",
            play: "pick4",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: &[],
        };
        let mut plan = reference_plan(&request)?;
        plan.tickets = vec![
            Ticket::new(vec![1, 2, 3, 4], vec![]),
            Ticket::new(vec![4, 5, 6, 7], vec![]),
        ];
        let spec = set("号码", Field::Main, 80, 4, 5, 2);
        let order = |issue: &str| {
            sizing::adaptive::pool_order(&Request { issue, ..request }, &plan, &spec, true)
                .into_iter()
                .map(|(n, _)| n)
                .collect::<Vec<_>>()
        };
        let mut seconds = BTreeSet::new();
        for n in 1..=20 {
            let issue = Game::Kl8.issue_for(2026, n);
            let picks = order(&issue);
            assert_eq!(picks, order(&issue));
            assert_eq!(picks[0], 4);
            assert!(picks[1..4].iter().all(|n| *n <= 3));
            assert!(picks[4..].iter().all(|n| *n >= 5));
            seconds.insert(picks[1]);
        }
        assert_eq!(seconds, BTreeSet::from([1, 2, 3]));
        Ok(())
    }

    #[test]
    fn all_structured_forms_expand_unique_and_equal_cost_tickets() -> anyhow::Result<()> {
        for game in Game::ALL {
            for (play, _) in game.plays() {
                let (main, max, extra, extra_max) = game.shape();
                for (form, _) in options(game, &play) {
                    if form == Form::Single || recommendation_block(game, &play, form).is_some() {
                        continue;
                    }
                    let mut expected = None;
                    for role in Role::ALL {
                        let plan = generate_form(
                            &Request {
                                game,
                                issue: "2026137",
                                play: &play,
                                count: 8,
                                role,
                                sample: 0,
                                history: &[],
                            },
                            form,
                        )?;
                        assert_eq!(plan.form, form);
                        assert!(!plan.structure.as_ref().unwrap().zones.is_empty());
                        assert!(plan.tickets.len() > 1);
                        assert_eq!(
                            plan.tickets.len(),
                            plan.tickets.iter().collect::<BTreeSet<_>>().len()
                        );
                        assert_eq!(
                            plan.cost,
                            plan.tickets.len() as u64 * if play == "add" { 300 } else { 200 }
                        );
                        assert_eq!(
                            expected.get_or_insert(plan.tickets.len()),
                            &plan.tickets.len()
                        );
                        let main = if game == Game::Kl8 {
                            play[4..].parse()?
                        } else {
                            main
                        };
                        for ticket in &plan.tickets {
                            assert_eq!((ticket.main.len(), ticket.extra.len()), (main, extra));
                            assert!(ticket.main.iter().all(|&n| n <= max));
                            assert!(ticket.extra.iter().all(|&n| n <= extra_max));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn fixed_balls_and_special_zone_counts_are_preserved() -> anyhow::Result<()> {
        let plan = |game, play, form| {
            generate_form(
                &Request {
                    game,
                    issue: "2026137",
                    play,
                    count: 8,
                    role: Role::Primary,
                    sample: 0,
                    history: &[],
                },
                form,
            )
        };
        let dlt = plan(Game::Dlt, "add", Form::DantuoBoth)?;
        assert_eq!((dlt.tickets.len(), dlt.cost), (6, 1800));
        let zones = &dlt.structure.as_ref().unwrap().zones;
        assert!(dlt.tickets.iter().all(|ticket| {
            zones[0].fixed.iter().all(|n| ticket.main.contains(n))
                && zones[1].fixed.iter().all(|n| ticket.extra.contains(n))
        }));
        let dlt = plan(Game::Dlt, "add", Form::MultipleBoth)?;
        assert_eq!((dlt.tickets.len(), dlt.cost), (18, 5400));
        let ssq = plan(Game::Ssq, "standard", Form::DantuoBoth)?;
        assert_eq!((ssq.tickets.len(), ssq.cost), (8, 1600));
        assert!(plan(Game::Pl3, "group3", Form::Dantuo).is_err());
        assert!(plan(Game::Fc3d, "direct", Form::Dantuo).is_err());
        assert!(plan(Game::Kl8, "pick2", Form::Dantuo).is_err());
        let qxc = plan(Game::Qxc, "standard", Form::MultipleBoth)?;
        assert_eq!(qxc.tickets.len(), 8);
        assert!(plan(Game::Kl8, "pick1", Form::Dantuo).is_err());
        Ok(())
    }
}
