use super::*;

const AGENT: &str = "run/wsp/agent/a";
const OTHER: &str = "run/wsp/agent/b";

/// From lines like `12 <- 1 mark`, where a higher number started later.
fn all(lines: &[(u32, u32, Option<&str>)]) -> Processes {
    let process = |pid: u32, parent, mark: Option<&str>| Process {
        started: pid.into(),
        parent,
        mark: mark.map(Into::into),
        seen_with: None,
        memory: 1,
    };
    lines.iter().map(|(pid, parent, mark)| (*pid, process(*pid, *parent, *mark))).collect()
}

fn id(pid: u32) -> Identity {
    Identity { pid, started: pid.into() }
}

fn root(pid: u32, mark: &str, hidden: Hidden) -> Root {
    Root { mark: mark.into(), process: id(pid), around: 0, has_keeper: false, limited: false, hidden }
}

fn seen(all: &Processes, roots: &[Root]) -> Vec<(u32, String, usize)> {
    let found = programs(all, &owners(all, roots), roots, &HashMap::new(), |_, child| child.pid % 10 == 4);
    found.into_iter().map(|one| (one.top.pid, one.mark.to_string(), one.members.len())).collect()
}

#[test]
fn who_started_it_counts_more_than_what_it_says() {
    let all = all(&[
        (1, 0, None),
        (10, 1, None),
        (11, 10, Some(OTHER)),
        (12, 11, None),
        (20, 1, Some(OTHER)),
        (21, 20, None),
        (30, 1, None),
    ]);
    let found = seen(&all, &[root(10, AGENT, Hidden::Program)]);
    assert_eq!(found, [(11, AGENT.into(), 2), (20, OTHER.into(), 2)]);
}

#[test]
fn nothing_outside_of_the_limits_of_an_agent_belongs_to_it() {
    let all = all(&[(1, 0, None), (10, 1, None), (11, 10, None), (20, 1, Some(AGENT))]);
    let limited = Root { limited: true, ..root(10, AGENT, Hidden::Program) };
    assert_eq!(seen(&all, &[limited]), [(11, AGENT.into(), 1)]);
}

/// On a Mac, where limits have no view of processes of their own.
#[test]
fn what_was_seen_below_an_agent_stays_with_it_whatever_it_says() {
    let mut all = all(&[(10, 1, None), (20, 1, Some(OTHER)), (21, 20, None), (30, 1, Some(OTHER))]);
    all.get_mut(&20).unwrap().seen_with = Some(AGENT.into());
    let root = root(10, AGENT, Hidden::Program);
    assert_eq!(seen(&all, std::slice::from_ref(&root)), [(20, AGENT.into(), 2), (30, OTHER.into(), 1)]);
    let owners = owners(&all, &[root]);
    let proven: Vec<_> = [10, 20, 21, 30].iter().map(|pid| owners[pid].is_proven).collect();
    assert_eq!(proven, [true, true, true, false]);
}

#[test]
fn what_watches_over_the_limits_is_hidden_and_the_program_next_to_it_is_not() {
    let all = all(&[(10, 1, None), (11, 10, None), (12, 10, None), (13, 12, None)]);
    for (hidden, expected) in [
        (Hidden::Nothing, vec![(10, 3)]),
        (Hidden::Program, vec![(12, 2)]),
        (Hidden::These([id(10), id(11)].into()), vec![(12, 2)]),
    ] {
        let kept = Root { has_keeper: true, ..root(10, AGENT, hidden) };
        let found: Vec<_> = seen(&all, &[kept]).into_iter().map(|one| (one.0, one.2)).collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn what_holds_the_limits_is_hidden_and_what_was_cut_loose_in_there_is_not() {
    let all =
        all(&[(10, 1, None), (11, 10, None), (12, 11, None), (13, 12, None), (14, 13, None), (15, 11, None)]);
    for (hidden, expected) in [(Hidden::Program, vec![14, 15]), (Hidden::Nothing, vec![13, 15])] {
        let limited = Root { around: 3, limited: true, ..root(10, AGENT, hidden) };
        let tops: Vec<_> = seen(&all, &[limited]).into_iter().map(|one| one.0).collect();
        assert_eq!(tops, expected);
    }
}

#[test]
fn helpers_of_an_agent_are_hidden_only_while_they_are_the_same_process() {
    let all = all(&[(10, 1, None), (11, 10, None), (12, 11, None), (13, 11, None)]);
    let mut gone = id(13);
    gone.started = 5;
    let these = Hidden::These([id(10), id(11), id(12), gone].into());
    assert_eq!(seen(&all, &[root(10, AGENT, these)]), [(13, AGENT.into(), 1)]);
    assert_eq!(seen(&all, &[root(10, AGENT, Hidden::Everything)]), []);
}

/// Here, a process whose number ends in 4 talks with its parent.
#[test]
fn helpers_that_come_later_are_hidden_and_what_they_run_is_not() {
    let all = all(&[
        (10, 1, None),
        (11, 10, None),
        (12, 11, None),
        (14, 12, None),
        (24, 14, None),
        (25, 24, None),
        (34, 11, None),
        (35, 12, None),
        (44, 35, None),
    ]);
    let ready = Hidden::These([id(10), id(11), id(12)].into());
    let limited = Root { around: 2, limited: true, ..root(10, AGENT, ready) };
    let found = seen(&all, &[limited]);
    let expected = [(25, 1), (34, 1), (35, 2)].map(|(pid, members)| (pid, AGENT.into(), members));
    assert_eq!(found, expected, "what a helper runs, what was cut loose, and a command with its helper");
}

#[test]
fn a_number_that_was_used_again_makes_nobody_related() {
    let mut all = all(&[(10, 1, None), (20, 1, None), (21, 20, None)]);
    // The real parent of 21 is gone, and a process of the agent got its number later.
    all.get_mut(&20).unwrap().started = 99;
    let mut roots = [root(20, AGENT, Hidden::Nothing)];
    roots[0].process.started = 99;
    assert_eq!(seen(&all, &roots), [(20, AGENT.into(), 1)]);
    roots[0].process.started = 7;
    assert_eq!(seen(&all, &roots), [], "the root itself is another process now");
}

#[test]
fn a_list_that_was_read_while_it_changed_never_hangs() {
    let all: Processes = [(1, 2), (2, 1)]
        .map(|(pid, parent)| (pid, Process { parent, mark: Some(AGENT.into()), ..Process::default() }))
        .into();
    assert_eq!(owners(&all, &[]).len(), 2);
    seen(&all, &[]);
}

#[test]
fn a_program_has_each_port_once_with_its_widest_reach() {
    let all = all(&[(10, 1, Some(AGENT)), (11, 10, None), (12, 10, None)]);
    let port = |number, reach| Port { number, reach };
    let ports = HashMap::from([
        (11, vec![port(3000, Reach::ThisComputer), port(80, Reach::Network)]),
        (12, vec![port(3000, Reach::Network), port(3000, Reach::ThisComputer)]),
    ]);
    let found = programs(&all, &owners(&all, &[]), &[], &ports, |_, _| false);
    assert_eq!(found[0].ports, [port(80, Reach::Network), port(3000, Reach::Network)]);
    assert_eq!(found[0].memory, 3);
}

#[test]
fn only_loopback_addresses_stay_on_this_computer() {
    for (address, expected) in [
        ("127.0.0.1", Reach::ThisComputer),
        ("127.8.0.1", Reach::ThisComputer),
        ("::1", Reach::ThisComputer),
        ("::ffff:127.0.0.1", Reach::ThisComputer),
        ("0.0.0.0", Reach::Network),
        ("::", Reach::Network),
        ("192.168.1.5", Reach::Network),
    ] {
        assert_eq!(reach(address.parse().unwrap()), expected, "{address}");
    }
}
