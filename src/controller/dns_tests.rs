use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

use crate::api::conditions::{Parts, reason};
use crate::api::{
    Exposure, ExposureSpec, ExposureStatus, PartState, Publication, ServiceRef, SpecHostname,
};
use crate::controller::dns::{self, Names, Seen, recorded, settled, unparsable, unserved};
use crate::controller::routes::Outcome;
use crate::model::Hostname;
use crate::planner::dns::Decision;
use crate::providers::ProviderError;

const VIP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

fn hostname(label: &str) -> Hostname {
    Hostname::parse(&format!("{label}.home.example.com")).unwrap()
}

fn names(labels: &[&str]) -> Vec<Hostname> {
    labels.iter().map(|label| hostname(label)).collect()
}

fn ok(decision: Decision) -> Result<(Decision, bool), ProviderError> {
    Ok((decision, false))
}

#[test]
fn what_is_wanted_follows_the_route_the_spec_and_the_status() {
    let spec = names(&["git", "old"]);
    let previous = vec![
        crate::api::PublishedName::internal(&hostname("gone")),
        crate::api::PublishedName {
            scope: crate::api::EXTERNAL.to_owned(),
            hostname: "public.example.com".to_owned(),
        },
    ];

    // The route publishes `git`: it gets the address. `old`, of the spec,
    // and `gone`, of the status, lose their records. The public name is not
    // the business of these providers.
    let wanted = dns::wanted(&Names::Follows(names(&["git"])), &spec, &previous, &[VIP]);
    assert_eq!(
        wanted,
        vec![
            (hostname("git"), Some(vec![VIP])),
            (hostname("gone"), None),
            (hostname("old"), None),
        ],
        "in the order of the names"
    );

    // Gone: every record goes.
    let wanted = dns::wanted(&Names::Gone, &spec, &previous, &[VIP]);
    assert_eq!(
        wanted,
        vec![
            (hostname("git"), None),
            (hostname("gone"), None),
            (hostname("old"), None),
        ]
    );

    // Held: nothing is asked of anybody.
    assert!(dns::wanted(&Names::Held, &spec, &previous, &[VIP]).is_empty());
}

#[test]
fn the_names_come_from_the_outcome_of_the_route() {
    let follows = Outcome::Applied {
        hostnames: names(&["git"]),
        changed: false,
    };
    assert!(matches!(dns::Names::from(&follows), Names::Follows(_)));
    assert!(matches!(dns::Names::from(&Outcome::Disabled), Names::Gone));
    let lost = Outcome::Settled {
        state: PartState::failed(reason::HOSTNAME_CONFLICT, "claimed"),
        retry: false,
    };
    assert!(matches!(dns::Names::from(&lost), Names::Gone));
    let failed = Outcome::Settled {
        state: PartState::failed(reason::FAILED, "timeout"),
        retry: true,
    };
    assert!(matches!(dns::Names::from(&failed), Names::Held));
}

#[test]
fn a_route_published_in_spite_of_a_conflict_is_followed_for_its_names() {
    // One of the two names is claimed by an Exposure that is older. The
    // route of the other is published, so it resolves: without its records
    // the route is there, under a name that does not resolve.
    let spec = names(&["claimed", "free"]);
    let partly = Outcome::Partly {
        hostnames: names(&["free"]),
        changed: true,
        message: "claimed.home.example.com is claimed elsewhere".to_owned(),
    };
    assert!(matches!(dns::Names::from(&partly), Names::Follows(_)));
    let wanted = dns::wanted(&dns::Names::from(&partly), &spec, &[], &[VIP]);
    assert_eq!(
        wanted,
        vec![
            (hostname("claimed"), None),
            (hostname("free"), Some(vec![VIP]))
        ]
    );

    // The status lists the name that has its records, and not the other.
    let seen = [
        (hostname("claimed"), Seen::Gone),
        (hostname("free"), Seen::There),
    ]
    .into_iter()
    .collect::<BTreeMap<_, _>>();
    let published = dns::published(&spec, &[], &[seen]);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].hostname, hostname("free").as_str());
}

#[test]
fn an_answer_is_read_into_what_the_provider_saw() {
    assert_eq!(Seen::from(Some(&[VIP]), ok(Decision::InSync)), Seen::There);
    assert_eq!(Seen::from(None, ok(Decision::InSync)), Seen::Gone);
    assert_eq!(
        Seen::from(Some(&[VIP]), ok(Decision::NotManaged)),
        Seen::NotApplicable
    );
    assert!(matches!(
        Seen::from(Some(&[VIP]), ok(Decision::Conflict("x".to_owned()))),
        Seen::Conflict(_)
    ));
    assert_eq!(
        Seen::from(None, Err(ProviderError::Retryable("boom".to_owned()))),
        Seen::Unknown {
            reason: reason::FAILED,
            message: "boom".to_owned(),
            retry: true,
        }
    );
    let refused = ProviderError::permanent(reason::AUTHENTICATION_FAILED, "the key");
    assert_eq!(
        Seen::from(Some(&[VIP]), Err(refused)),
        Seen::Unknown {
            reason: reason::AUTHENTICATION_FAILED,
            message: "the key".to_owned(),
            retry: false,
        }
    );
    // A provider that stopped before the records are as desired is a
    // failure that passes.
    assert!(matches!(
        Seen::from(Some(&[VIP]), ok(Decision::Change(Vec::new()))),
        Seen::Unknown { retry: true, .. }
    ));
}

#[test]
fn what_a_provider_saw_becomes_its_condition() {
    let mut seen = BTreeMap::new();
    assert_eq!(
        settled(&seen),
        (
            PartState::ready(
                reason::APPLIED,
                "no hostname is published; no record is left"
            ),
            false
        )
    );

    seen.insert(hostname("a"), Seen::There);
    seen.insert(hostname("b"), Seen::Gone);
    assert_eq!(
        settled(&seen),
        (
            PartState::ready(reason::APPLIED, "1 hostname has its records"),
            false
        )
    );
    seen.insert(hostname("c"), Seen::There);
    assert_eq!(
        settled(&seen).0,
        PartState::ready(reason::APPLIED, "2 hostnames have their records")
    );

    // A record of somebody else: a conflict, and no retry.
    let conflict =
        "c.home.example.com is marked for another owner: homie/owner=home-2/git/git/uid-9";
    seen.insert(hostname("c"), Seen::Conflict(conflict.to_owned()));
    assert_eq!(
        settled(&seen),
        (
            PartState::failed(reason::CONFLICTING_RECORD, conflict),
            false
        )
    );

    // A failure that passes is never hidden: the conflict is said, and the
    // pass is retried.
    seen.insert(
        hostname("d"),
        Seen::Unknown {
            reason: reason::FAILED,
            message: "no answer within the timeout".to_owned(),
            retry: true,
        },
    );
    let (state, retry) = settled(&seen);
    assert_eq!(
        state,
        PartState::failed(
            reason::CONFLICTING_RECORD,
            format!("{conflict}; and more hostnames")
        )
    );
    assert!(retry);

    // A name the provider has no zone for is no failure, and it hides none:
    // the first name in order that is not delivered still says why.
    seen.insert(hostname("aa"), Seen::NotApplicable);
    assert_eq!(
        settled(&seen).0,
        PartState::failed(
            reason::CONFLICTING_RECORD,
            format!("{conflict}; and more hostnames")
        )
    );
}

#[test]
fn a_name_under_no_zone_of_a_provider_is_not_its_failure() {
    let mut seen = BTreeMap::new();
    seen.insert(hostname("b"), Seen::NotApplicable);
    let aside = PartState::NotApplicable(
        "no hostname is under a zone of this provider: nothing is written".to_owned(),
    );
    assert_eq!(settled(&seen), (aside.clone(), false));
    // The part counts for neither `Ready` nor `Degraded`.
    assert!(!aside.is_requested());
    assert!(!aside.is_degraded());

    seen.insert(hostname("a"), Seen::There);
    assert_eq!(
        settled(&seen).0,
        PartState::ready(
            reason::APPLIED,
            "1 hostname has its records; 1 is under no zone of this provider"
        )
    );
    seen.insert(hostname("c"), Seen::There);
    assert_eq!(
        settled(&seen).0,
        PartState::ready(
            reason::APPLIED,
            "2 hostnames have their records; 1 is under no zone of this provider"
        )
    );

    // Such a part among others: the Exposure is Ready and not Degraded.
    let parts = Parts {
        internal_route: PartState::ready(reason::APPLIED, "the route object is as desired"),
        external_route: PartState::Disabled,
        coredns: aside,
        mikrotik: PartState::ready(reason::APPLIED, "1 hostname has its records"),
        external_dns: PartState::Disabled,
    };
    assert!(crate::api::conditions::ready(&parts).is_ready());
    assert!(!crate::api::conditions::degraded(&parts));
}

#[test]
fn a_name_that_no_provider_has_a_zone_for_is_nobodys_to_deliver() {
    let answers = |seen: Seen| {
        let mut map = BTreeMap::new();
        map.insert(hostname("x"), seen);
        map
    };
    let deliver = vec![(hostname("x"), Some(vec![VIP]))];
    let nobody = Seen::Unserved(
        "x.home.example.com is under no zone of any DNS provider that is on: nothing is written"
            .to_owned(),
    );

    // Two providers, and the name is under no zone of either: both say so,
    // and the part fails with `ZoneNotManaged`.
    let mut seen = vec![answers(Seen::NotApplicable), answers(Seen::NotApplicable)];
    unserved(&mut seen, &deliver);
    assert_eq!(seen, vec![answers(nobody.clone()), answers(nobody.clone())]);
    assert_eq!(
        settled(&seen[0]).0,
        PartState::failed(
            reason::ZONE_NOT_MANAGED,
            "x.home.example.com is under no zone of any DNS provider that is on: nothing is written"
        )
    );

    // Another provider delivers the name: the one without a zone for it is
    // not asked to answer for that.
    let mut seen = vec![answers(Seen::NotApplicable), answers(Seen::There)];
    unserved(&mut seen, &deliver);
    assert_eq!(seen[0][&hostname("x")], Seen::NotApplicable);
    assert_eq!(seen[1][&hostname("x")], Seen::There);

    // A provider that cannot tell is not read as one without a zone.
    let unknown = Seen::Unknown {
        reason: reason::FAILED,
        message: "timeout".to_owned(),
        retry: true,
    };
    let mut seen = vec![answers(Seen::NotApplicable), answers(unknown.clone())];
    unserved(&mut seen, &deliver);
    assert_eq!(seen[1][&hostname("x")], unknown);

    // A name on its way out has nothing left to deliver, and with no
    // provider on, `NotConfigured` says it elsewhere.
    let mut seen = vec![answers(Seen::NotApplicable)];
    unserved(&mut seen, &[(hostname("x"), None)]);
    assert_eq!(seen[0][&hostname("x")], Seen::NotApplicable);
    let mut none: Vec<BTreeMap<Hostname, Seen>> = Vec::new();
    unserved(&mut none, &deliver);
    assert!(none.is_empty());
}

#[test]
fn an_error_says_its_hostname_and_its_reason() {
    let mut seen = BTreeMap::new();
    seen.insert(
        hostname("x"),
        Seen::Unknown {
            reason: reason::AUTHENTICATION_FAILED,
            message: "the key is not the one of the server".to_owned(),
            retry: false,
        },
    );
    assert_eq!(
        settled(&seen).0,
        PartState::failed(
            reason::AUTHENTICATION_FAILED,
            "x.home.example.com: the key is not the one of the server"
        )
    );
    assert!(matches!(
        dns::held(),
        PartState::Failed {
            reason: reason::ROUTE_NOT_READY,
            ..
        }
    ));
}

#[test]
fn what_stays_published_is_what_has_records_or_cannot_be_told() {
    use crate::api::PublishedName;

    let spec = names(&["git"]);
    let previous = vec![
        PublishedName::internal(&hostname("git")),
        PublishedName::internal(&hostname("gone")),
    ];
    // Both providers saw the same, for `gone`.
    fn both(second: &Seen) -> Vec<BTreeMap<Hostname, Seen>> {
        let mut coredns = BTreeMap::new();
        coredns.insert(hostname("git"), Seen::There);
        coredns.insert(hostname("gone"), second.clone());
        let mut mikrotik = BTreeMap::new();
        mikrotik.insert(hostname("git"), Seen::There);
        mikrotik.insert(hostname("gone"), second.clone());
        vec![coredns, mikrotik]
    }

    // Gone everywhere: the name leaves the status.
    assert_eq!(
        dns::published(&spec, &previous, &both(&Seen::Gone)),
        vec![PublishedName::internal(&hostname("git"))]
    );

    // Records somewhere: published.
    let mut coredns = BTreeMap::new();
    coredns.insert(hostname("git"), Seen::Conflict("theirs".to_owned()));
    coredns.insert(hostname("gone"), Seen::Gone);
    let mut mikrotik = BTreeMap::new();
    mikrotik.insert(hostname("git"), Seen::There);
    mikrotik.insert(hostname("gone"), Seen::Gone);
    assert_eq!(
        dns::published(&spec, &previous, &[coredns, mikrotik]),
        vec![PublishedName::internal(&hostname("git"))]
    );

    // Nobody could tell: a name published before stays until somebody can,
    // and a name nobody published is not claimed.
    let unknown = Seen::Unknown {
        reason: reason::FAILED,
        message: "timeout".to_owned(),
        retry: true,
    };
    assert_eq!(
        dns::published(&spec, &previous, &both(&unknown)),
        vec![
            PublishedName::internal(&hostname("git")),
            PublishedName::internal(&hostname("gone"))
        ]
    );
    // A name nobody published is not claimed on a failure alone, and a name
    // published before stays while nobody can tell.
    let alike = |seen: &Seen| {
        let mut answers = BTreeMap::new();
        answers.insert(hostname("git"), seen.clone());
        answers.insert(hostname("gone"), seen.clone());
        vec![answers.clone(), answers]
    };
    assert!(dns::published(&spec, &[], &alike(&unknown)).is_empty());
    assert_eq!(
        dns::published(&spec, &previous, &alike(&unknown)),
        vec![
            PublishedName::internal(&hostname("git")),
            PublishedName::internal(&hostname("gone"))
        ]
    );

    // A name of somebody else is not published, whoever says so, and a name
    // under no zone of the provider is not published by it.
    assert!(dns::published(&spec, &previous, &alike(&Seen::NotApplicable)).is_empty());
    assert!(dns::published(&spec, &previous, &alike(&Seen::Gone)).is_empty());
}

#[test]
fn the_names_of_a_deletion_come_from_the_spec_and_the_status() {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.home.example.com")],
            },
            external: Publication::default(),
        },
    );
    exposure.status = Some(ExposureStatus {
        published: vec![crate::api::PublishedName::internal(&hostname("old"))],
        ..ExposureStatus::default()
    });
    use kube::Resource as _;
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().name = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    assert_eq!(
        recorded(&exposure, "home-1"),
        names(&["git", "old"]),
        "the spec and the status, without doubles"
    );
}

#[test]
fn a_name_of_the_status_that_is_not_a_hostname_stays_as_it_is_written() {
    use crate::api::{INTERNAL, PublishedName};

    let spec = names(&["git"]);
    let stray = PublishedName {
        scope: INTERNAL.to_owned(),
        hostname: "not a hostname".to_owned(),
    };
    let previous = vec![PublishedName::internal(&hostname("git")), stray.clone()];
    let mut answers = BTreeMap::new();
    answers.insert(hostname("git"), Seen::There);

    assert_eq!(unparsable(&previous), vec![stray.clone()]);
    // No provider is asked for it.
    assert_eq!(
        dns::wanted(&Names::Gone, &spec, &previous, &[VIP]),
        vec![(hostname("git"), None)]
    );
    // It does not leave the status.
    assert_eq!(
        dns::published(&spec, &previous, &[answers]),
        vec![PublishedName::internal(&hostname("git")), stray]
    );
}
