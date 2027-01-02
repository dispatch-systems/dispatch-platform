//! Communications: the DSP's direct messages with the members of its Slack workspaces, and the
//! texts its dispatch phones relay, read and answered from Dispatch; and the phones themselves,
//! paired on Settings' DSP Connections. Its README says more.
mod api;
mod backend;
mod integrations;

/// Another feature's line of the DSP's phones, managed from its own card.
pub use api::lines;

/// How each member has the page look, as Settings keeps it for them.
pub use api::display::{
    BubbleShape, EmployeeColor, LineSpacing, ListPreview, ListRows, ListWidth, MessageDisplay,
    MessageLayout, MessageStyle, ProfileOpens, Spacing, TeamColor, TeamSide, Times,
};
/// What its API answers with, which the app writes to TypeScript.
pub use api::types::{
    Communications, CommunicationsUpdates, CommunicationsUpload, CommunicationsWaiting,
    CommunicationsWorkspace, ComposeLimits, Contact, Contacts, Conversation, ConversationKind,
    ConversationMessages, ConversationState, ConversationWindow, Conversations, Correspondent,
    DayOrigin, Direction, DispatchPhone, Elsewhere, FileStatus, GifSearch, GifVersion, Group,
    GroupChoice, GroupChoiceKind, GroupChoices, GroupEntry, GroupMember, GroupMessages,
    GroupPeople, GroupPerson, GroupPersonState, GroupProgress, Message, MessageFile, MessageGif,
    MessageGroup, MessageNeighbor, MessageRange, MessageRenderContext, MessageSenderIdentity,
    NotSent, Pace, PairingStatus, PhoneApp, PhoneHealth, PhonePairing, PhonePairingStatus,
    PhoneRow, Phones, Profile, PushKey, QuickReplies, Reachable, RouteDriver, RunOrigin,
    SelectionOrigins, Sender, SentMessage, TextContact, TextContacts, TextPeople, TextStatus,
    Today, TodaysRoutes, Typing, WaitingMessage, WindowOrigins, Workday, Writing,
};

use dispatch_core::db::{
    Kind, Migration, OwnMigrations,
    migrations::Apply::{Code, Sql},
};
use dispatch_core::{
    manifest::{Audit, Deleting, Feature, Loads, feature, optional, page_source, perm, sub},
    tenancy::api::audit::AuditArea::Connections,
};
use dispatch_routes_contract::RouteDataChanged;

pub const FEATURE: Feature = Feature {
    place: 95,
    switch: optional("communications", "Dispatch Phone", &[]),
    // Choosing a GIF of KLIPY's for a message, switched on its own.
    subfeatures: &[sub(backend::gifs::PART, "GIFs")],
    // It works through Slack: what's written to the app in the DSP's workspaces; and through its
    // own dispatch phones, which relay the texts its number receives and sends.
    depends_on: &["slack"],
    // Reading the DSP's conversations and answering them, one permission for both; and pairing,
    // renaming and removing its phones, as those who manage the DSP's connections may too.
    permissions: &[
        perm("communications.use", "Use Dispatch Phone", 95),
        perm("phones.manage", "Manage Phones", 150),
    ],
    // How the page looks to each member, their own, on Settings' Display page; and the DSP's
    // quick replies, on its own page.
    settings: &[
        backend::display::DISPLAY,
        backend::quick_replies::QUICK_REPLIES,
    ],
    routes: api::routes::routes,
    domains: &[backend::storage::DOMAIN],
    tables: &[
        ("platform", &["communications_audit_receipts"]),
        (
            "dsp",
            &[
                "communications_conversations",
                "communications_messages",
                "communications_files",
                "communications_changes",
                "communications_groups",
                "communications_group_people",
                "communications_group_messages",
                "communications_deliveries",
                "communications_group_uploads",
                "communications_replies",
                "communications_text_conversations",
                "communications_contacts",
                "communications_blocked",
                "communications_line_contacts",
                "communications_line_blocked",
                "communications_refiling",
                "communications_live_days",
                "phones_devices",
                "phones_sms_pauses",
                "phones_pairings",
                "phones_texts",
                "phones_attempts",
                "phones_files",
                "phones_change",
                "phones_contacts",
                "communications_automated_texts",
                "communications_automated_chat",
                "communications_push",
                "communications_line_push",
                "communications_origin_state",
                "communications_origin_control",
                "communications_origin_builds",
                "communications_slack_origins",
                "communications_text_origins",
            ],
        ),
    ],
    own_migrations: &[
        OwnMigrations {
            kind: Kind::PLATFORM,
            list: &[Migration {
                id: 1,
                name: "communications_audit_receipts",
                apply: Sql(include_str!(
                    "migrations/platform/0001_communications_audit_receipts.sql"
                )),
            }],
        },
        OwnMigrations {
            kind: Kind::DSP,
            list: &[
                Migration {
                    id: 1,
                    name: "communications",
                    apply: Sql(include_str!("migrations/dsp/0001_communications.sql")),
                },
                Migration {
                    id: 2,
                    name: "communications_groups",
                    apply: Sql(include_str!(
                        "migrations/dsp/0002_communications_groups.sql"
                    )),
                },
                Migration {
                    id: 3,
                    name: "communications_grouped",
                    apply: Code(backend::slack::storage::add_groups),
                },
                Migration {
                    id: 4,
                    name: "communications_texts",
                    apply: Sql(include_str!("migrations/dsp/0004_communications_texts.sql")),
                },
                Migration {
                    id: 5,
                    name: "communications_picked",
                    apply: Sql(include_str!(
                        "migrations/dsp/0005_communications_picked.sql"
                    )),
                },
                Migration {
                    id: 6,
                    name: "communications_texts_done",
                    apply: Code(backend::texts::storage::add_text_done),
                },
                // The phones' tables, adopted from Phones as its migrations 1 and 2 made them: on a
                // database they ran in, each finds what it makes there already.
                Migration {
                    id: 7,
                    name: "phones",
                    apply: Sql(include_str!("migrations/dsp/0007_phones.sql")),
                },
                Migration {
                    id: 8,
                    name: "phones_pairing_ids",
                    apply: Code(backend::phone::storage::add_pairing_ids),
                },
                // Each text filed on the phone side's row of it, as its copy had it filed.
                Migration {
                    id: 9,
                    name: "phones_texts_filed",
                    apply: Code(backend::texts::storage::add_filing),
                },
                // The copy of each text filed that migration 9 took the filing from, and how far it
                // had read, dropped.
                Migration {
                    id: 10,
                    name: "communications_texts_dropped",
                    apply: Sql(include_str!(
                        "migrations/dsp/0010_communications_texts_dropped.sql"
                    )),
                },
                Migration {
                    id: 11,
                    name: "phones_app_version_codes",
                    apply: Code(backend::phone::storage::add_app_version_codes),
                },
                // Each earlier attempt at a text, by the phone it was given to, as Retry may move a
                // text to another phone.
                Migration {
                    id: 12,
                    name: "phones_attempts",
                    apply: Sql(include_str!("migrations/dsp/0012_phones_attempts.sql")),
                },
                // How far within its millisecond each conversation's latest Done covered.
                Migration {
                    id: 13,
                    name: "communications_done_places",
                    apply: Code(backend::slack::storage::add_done_places),
                },
                // How each phone last said it stands, with each wait on its outbox.
                Migration {
                    id: 14,
                    name: "phones_health",
                    apply: Code(backend::phone::storage::add_health),
                },
                // Each answer noted before it goes to Slack.
                Migration {
                    id: 15,
                    name: "communications_replies",
                    apply: Sql(include_str!(
                        "migrations/dsp/0015_communications_replies.sql"
                    )),
                },
                // Videos a phone keeps until someone plays them, with a picture of each one's first
                // frame.
                Migration {
                    id: 16,
                    name: "phones_files_on_phone",
                    apply: Code(backend::phone::storage::add_on_phone),
                },
                // The days still to file again, when each live day ended, and since when each text
                // waiting to be filed couldn't be placed.
                Migration {
                    id: 17,
                    name: "communications_days",
                    apply: Code(backend::texts::storage::add_days),
                },
                // Each browser a member is told of new messages in, with Dispatch closed.
                Migration {
                    id: 18,
                    name: "communications_push",
                    apply: Sql(include_str!("migrations/dsp/0018_communications_push.sql")),
                },
                // The GIF of KLIPY's a message carries, by its KLIPY addresses.
                Migration {
                    id: 19,
                    name: "communications_gifs",
                    apply: Code(backend::gifs::add_gifs),
                },
                Migration {
                    id: 20,
                    name: "communications_incoming_indexes",
                    apply: Sql(include_str!(
                        "migrations/dsp/0020_communications_incoming_indexes.sql"
                    )),
                },
                Migration {
                    id: 21,
                    name: "communications_outgoing_indexes",
                    apply: Sql(include_str!(
                        "migrations/dsp/0021_communications_outgoing_indexes.sql"
                    )),
                },
                Migration {
                    id: 22,
                    name: "communications_origins",
                    apply: Sql(include_str!(
                        "migrations/dsp/0022_communications_origins.sql"
                    )),
                },
                // The line each phone serves, and each code pairs a phone to: Dispatch Phone's own, or
                // another feature's.
                Migration {
                    id: 23,
                    name: "phones_lines",
                    apply: Code(backend::phone::storage::add_lines),
                },
                // Each line's texting its own: its conversations, the names it saved and the numbers
                // it blocked, the changes its pages wait on, and the browsers told of its messages.
                Migration {
                    id: 24,
                    name: "communications_lines",
                    apply: Code(backend::texts::storage::add_lines),
                },
                // The drivers picked for work phones, dropped with Pick driver.
                Migration {
                    id: 25,
                    name: "communications_picked_dropped",
                    apply: Sql(include_str!(
                        "migrations/dsp/0025_communications_picked_dropped.sql"
                    )),
                },
                // Each day with texts under a work phone nobody had, filed again, so a number someone in
                // Driver Match has moves to its own conversation.
                Migration {
                    id: 26,
                    name: "communications_work_phones_refiled",
                    apply: Sql(include_str!(
                        "migrations/dsp/0026_communications_work_phones_refiled.sql"
                    )),
                },
                // Each phone's contacts, for a line that keeps its contacts on its phones, and the
                // names saved for it to save.
                Migration {
                    id: 27,
                    name: "phones_contacts",
                    apply: Sql(include_str!("migrations/dsp/0027_phones_contacts.sql")),
                },
                // The texts automations ask for, each kept once by its key until a phone takes it,
                // and the automation a text was sent for.
                Migration {
                    id: 28,
                    name: "communications_automated_texts",
                    apply: Code(backend::automation::sms::add_automated),
                },
                // The videos asked for and those whose bytes came, found by when.
                Migration {
                    id: 29,
                    name: "phones_files_live",
                    apply: Sql(include_str!("migrations/dsp/0029_phones_files_live.sql")),
                },
                Migration {
                    id: 30,
                    name: "communications_automated_chat",
                    apply: Code(backend::automation::chat::migrate),
                },
                Migration {
                    id: 31,
                    name: "communications_pending_audit",
                    apply: Code(backend::automation::audited::migrate),
                },
                Migration {
                    id: 32,
                    name: "phones_sms_pauses",
                    apply: Sql(include_str!("migrations/dsp/0032_phones_sms_pauses.sql")),
                },
                // A new live day can begin during the previous day's two hours of replies.
                Migration {
                    id: 33,
                    name: "communications_live_start",
                    apply: Code(backend::texts::storage::add_live_start),
                },
                Migration {
                    id: 34,
                    name: "communications_private_delivery",
                    apply: Sql(include_str!(
                        "migrations/dsp/0034_communications_private_delivery.sql"
                    )),
                },
            ],
        },
    ],
    // Its dispatch phones are the DSP's own, managed on DSP Connections.
    dsp_connection: true,
    // The key pair its pushes to members' browsers are signed with (VAPID); how many megabytes
    // of pictures and files the server keeps cached copies of; and its KLIPY API key, for GIFs.
    env: &[
        &[backend::push::webpush::KEY],
        &["PICTURE_CACHE_MB"],
        &[backend::gifs::KEY],
    ],
    // KLIPY, which the page searches for GIFs and shows them from, straight from the browser, as
    // its terms have it.
    page_sources: &[
        page_source(
            "communications.klipy_api",
            Loads::Calls,
            "https://api.klipy.com",
        ),
        page_source(
            "communications.klipy_media",
            Loads::Images,
            "https://static.klipy.com",
        ),
        page_source(
            "communications.klipy_media_1",
            Loads::Images,
            "https://static1.klipy.com",
        ),
        page_source(
            "communications.klipy_media_2",
            Loads::Images,
            "https://static2.klipy.com",
        ),
    ],
    // Catching up on what Dispatch didn't hear of, hourly and as the server starts; downloading
    // what members attach, keeping answers that went to Slack unkept, sending what's due to go to
    // groups' people, filing texts waiting to be filed, filing the days noted and today's again
    // where they belong now, and letting go of the videos phones sent an hour before, every minute;
    // letting go of photos and the phones' pictures never sent, bytes no file keeps and codes
    // expired, hourly; watching each DSP whose members are told in a browser for what to push;
    // copying the bytes of both to the object store, hourly; and keeping the server's cached
    // copies within its limit, hourly on its own, so copying never holds it up.
    maintenance: &[
        integrations::messages::catch_up::MAINTENANCE,
        backend::slack::files::MAINTENANCE,
        backend::slack::reply::MAINTENANCE,
        backend::slack::delivery::MAINTENANCE,
        backend::texts::filing::MAINTENANCE,
        backend::origins::backfill::MAINTENANCE,
        backend::phone::tidy::MAINTENANCE,
        backend::automation::sms::MAINTENANCE,
        backend::push::MAINTENANCE,
        backend::copies::MAINTENANCE,
        backend::copies::CACHE,
    ],
    // Dispatch Phone's phones no one heard from for half an hour of the day.
    troubles: Some(backend::phone::offline::offline),
    // A development DSP's stand-in phone, and the texts it received.
    demo: Some(backend::phone::demo::demo),
    // Pairing, renaming and removing its phones, under Connections.
    audit: Audit {
        areas: &[("phones.", Connections)],
        ..Audit::NONE
    },
    // Filing a day's texts again as its route data changes.
    on: &[dispatch_core::on!(
        RouteDataChanged,
        backend::texts::filing::refile
    )],
    // On from the start in every workspace, in place of Slack's answer that DSP Messaging is
    // unavailable.
    integrations: &[integrations::messages::INTEGRATION],
    // Drop a deleted DSP's temporary receipts and cached group messages, and keep the pictures a
    // restored DSP's backup doesn't know yet.
    deleting: Deleting {
        forget: Some(backend::automation::audited::forget),
        forgotten: Some(|_, dsp| backend::slack::delivery::forgotten(dsp)),
        restored: Some(backend::copies::restored),
        ..Deleting::NONE
    },
    // What it offers every other feature and agent tool, through its contract.
    exposes: &[dispatch_core::expose!(
        dyn dispatch_communications_contract::AutomatedTexts,
        &backend::automation::exposed::EXPOSED,
        "automated_texts",
        "Queues automated texts and private Slack messages once per key, paces delivery and reports each outcome.",
    )],
    ..feature("communications")
};

/// Its API types, which the app's export writes to TypeScript in its `api/generated/`.
#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    dispatch_core::typescript!(
        cfg,
        Communications,
        DispatchPhone,
        CommunicationsWaiting,
        WaitingMessage,
        PushKey,
        CommunicationsWorkspace,
        Conversation,
        ConversationKind,
        ConversationState,
        Correspondent,
        Message,
        TextStatus,
        Direction,
        Sender,
        MessageFile,
        MessageGif,
        GifVersion,
        GifSearch,
        FileStatus,
        Conversations,
        ConversationMessages,
        ConversationWindow,
        WindowOrigins,
        SelectionOrigins,
        RunOrigin,
        DayOrigin,
        MessageRange,
        MessageNeighbor,
        MessageRenderContext,
        MessageSenderIdentity,
        SentMessage,
        ComposeLimits,
        Elsewhere,
        Workday,
        TodaysRoutes,
        RouteDriver,
        Contacts,
        Contact,
        TextContacts,
        TextContact,
        TextPeople,
        Profile,
        Today,
        Pace,
        Typing,
        Writing,
        CommunicationsUpdates,
        CommunicationsUpload,
        MessageGroup,
        Group,
        GroupEntry,
        GroupProgress,
        GroupMessages,
        GroupPeople,
        GroupPerson,
        GroupPersonState,
        NotSent,
        GroupChoices,
        Reachable,
        GroupMember,
        GroupChoice,
        GroupChoiceKind,
        MessageDisplay,
        LineSpacing,
        Spacing,
        MessageLayout,
        MessageStyle,
        TeamSide,
        BubbleShape,
        Times,
        TeamColor,
        EmployeeColor,
        ListWidth,
        ListRows,
        ListPreview,
        ProfileOpens,
        Phones,
        PhoneApp,
        PhoneRow,
        PhoneHealth,
        PhonePairing,
        PhonePairingStatus,
        PairingStatus,
        QuickReplies,
    )
}
