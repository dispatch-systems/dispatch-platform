use super::{Hub, Member, Person, Ticket, Who};

fn hub() -> Hub {
    Hub {
        origin: "https://games.example.test".into(),
        secret: "a-secret-of-the-hubs".into(),
        live: false,
    }
}

/// The hub reads exactly this: the example is made outside Dispatch, from the contract.
#[test]
fn a_ticket_is_signed_as_the_hub_reads_it() {
    let ticket = Ticket {
        id: "000102030405060708090a0b0c0d0e0f".into(),
        at: 1_798_000_000_000,
        who: Who::Member(Member {
            dsp: "dsp_1".into(),
            member: "user_1".into(),
            person: Person {
                first: "Maria".into(),
                last: "G".into(),
                owner: false,
                email: None,
            },
        }),
    };
    assert_eq!(
        hub().signed(&ticket).unwrap(),
        "eyJpZCI6IjAwMDEwMjAzMDQwNTA2MDcwODA5MGEwYjBjMGQwZTBmIiwiYXQiOjE3OTgwMDAwMDAwMDAsImtpbmQi\
         OiJtZW1iZXIiLCJkc3AiOiJkc3BfMSIsIm1lbWJlciI6InVzZXJfMSIsImZpcnN0IjoiTWFyaWEiLCJsYXN0Ijoi\
         RyIsIm93bmVyIjpmYWxzZSwiZW1haWwiOm51bGx9.paxbCm0uPgIdzlwXQ0tpevr9v9mnlYfS1NbVyIp7AVg"
    );
}
