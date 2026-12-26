use super::{conversations::merge_conversation, EncryptedStore, IdentityConflictKind, StoreError};
use bloom_domain::{
    Conversation, ConversationId, ConversationKind, Handle, HandleKind, Participant,
};
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

fn stable_id(id: &ConversationId) -> Result<String, StoreError> {
    serde_json::to_string(id).map_err(|_| StoreError::Schema)
}

fn stored_conversations(
    connection: &rusqlite::Connection,
) -> Result<Vec<Conversation>, StoreError> {
    let mut statement = connection.prepare("SELECT data FROM conversations")?;
    let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    rows.map(|row| serde_json::from_slice(&row?).map_err(|_| StoreError::Schema))
        .collect()
}

fn write_conversation(
    tx: &rusqlite::Transaction<'_>,
    conversation: &Conversation,
) -> Result<(), StoreError> {
    let key = stable_id(&conversation.id)?;
    let data = serde_json::to_vec(conversation).map_err(|_| StoreError::Schema)?;
    tx.execute(
        "INSERT INTO conversations(id, created_at, last_message_at, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET created_at=excluded.created_at, last_message_at=excluded.last_message_at, data=excluded.data",
        params![key, conversation.created_at, conversation.last_message_at, data],
    )?;
    Ok(())
}

/// Non-destructively associate exact direct-chat identities while retaining every
/// original conversation row and message. The canonical row carries alias IDs;
/// list/history APIs resolve those IDs back to the canonical thread.
pub fn reconcile_direct_conversation(
    store: &mut EncryptedStore,
    incoming: &Conversation,
) -> Result<(Conversation, usize), StoreError> {
    let records = stored_conversations(&store._connection)?;
    reconcile_direct_conversation_with_records(store, incoming, &records)
}

/// Reconcile against a caller-provided snapshot so bulk listing does not
/// re-read and decode every conversation once per duplicate group.
fn reconcile_direct_conversation_with_records(
    store: &mut EncryptedStore,
    incoming: &Conversation,
    records: &[Conversation],
) -> Result<(Conversation, usize), StoreError> {
    let matching = || {
        records
            .iter()
            .filter(|row| row.id == incoming.id || row.aliases.contains(&incoming.id))
    };
    let Some(handle) = direct_handle(incoming) else {
        if incoming.kind == ConversationKind::Group
            && matching().any(|row| {
                row.kind == ConversationKind::Direct
                    && !is_legacy_count_misclassified_group(row, incoming)
            })
        {
            return Err(StoreError::IdentityConflict(
                IdentityConflictKind::IncomingGroup,
            ));
        }
        merge_conversation(store, incoming)?;
        return Ok((incoming.clone(), 0));
    };
    let identity = handle_key(handle).ok_or(StoreError::Schema)?;
    for row in matching() {
        let conflict = if row.kind == ConversationKind::Group {
            if is_legacy_count_misclassified_direct(row, incoming, &identity) {
                // The existing-row branch below relabels this same row Direct
                // and retains its history; no other identity is merged.
                continue;
            }
            IdentityConflictKind::StoredGroup
        } else {
            match direct_handle(row).and_then(handle_key) {
                None => IdentityConflictKind::UnresolvedStoredRecipient,
                Some(stored) if stored != identity => {
                    IdentityConflictKind::DifferentDirectRecipient
                }
                Some(_) => continue,
            }
        };
        return Err(StoreError::IdentityConflict(conflict));
    }
    let synthetic_id = synthetic_id(handle);
    let tx = store._connection.transaction()?;

    let mut candidates = records
        .iter()
        .filter(|stored| {
            stored.id.transport() == incoming.id.transport()
                && (stored.id == incoming.id
                    || stored.aliases.contains(&incoming.id)
                    || direct_handle(stored).and_then(handle_key).as_deref() == Some(&identity))
        })
        .cloned()
        .collect::<Vec<_>>();

    if let Some(existing) = candidates.iter_mut().find(|row| row.id == incoming.id) {
        existing.remote_id = incoming.remote_id.clone();
        existing.kind = incoming.kind.clone();
        if incoming.title.is_some() {
            existing.title = incoming.title.clone();
        }
        if !incoming.participants.is_empty() {
            existing.participants = incoming.participants.clone();
        }
        existing.created_at = match (existing.created_at, incoming.created_at) {
            (0, value) => value,
            (value, 0) => value,
            (left, right) => left.min(right),
        };
        existing.last_message_at = existing.last_message_at.max(incoming.last_message_at);
    } else {
        candidates.push(incoming.clone());
    }
    candidates.sort_by(|left, right| left.id.value().cmp(right.id.value()));

    // Keep the canonical row stable across refreshes: the recipient-shaped row
    // first, then the row that already carries the aliases from an earlier pass.
    // Electing the incoming row each time made the canonical ID (and its
    // routing GUID) rotate on every metadata replay.
    let canonical_index = candidates
        .iter()
        .position(|row| row.id.value() == synthetic_id)
        .or_else(|| {
            candidates
                .iter()
                .enumerate()
                .filter(|(_, row)| !row.aliases.is_empty())
                .max_by(|(_, left), (_, right)| {
                    left.aliases
                        .len()
                        .cmp(&right.aliases.len())
                        .then_with(|| right.id.value().cmp(left.id.value()))
                })
                .map(|(index, _)| index)
        })
        .or_else(|| candidates.iter().position(|row| row.id == incoming.id))
        .unwrap_or_else(|| {
            candidates
                .iter()
                .enumerate()
                .min_by_key(|(_, row)| {
                    (
                        if row.created_at == 0 {
                            i64::MAX
                        } else {
                            row.created_at
                        },
                        row.id.value(),
                    )
                })
                .map(|(index, _)| index)
                .unwrap_or(0)
        });
    let mut canonical = candidates
        .get(canonical_index)
        .cloned()
        .unwrap_or_else(|| incoming.clone());
    let old_alias_count = canonical.aliases.len();

    let mut aliases = BTreeMap::<String, ConversationId>::new();
    for row in &candidates {
        for alias in &row.aliases {
            if alias != &canonical.id {
                aliases.insert(stable_id(alias)?, alias.clone());
            }
        }
        if row.id != canonical.id {
            aliases.insert(stable_id(&row.id)?, row.id.clone());
        }
    }
    canonical.aliases = aliases.into_values().collect();
    canonical
        .aliases
        .sort_by(|left, right| left.value().cmp(right.value()));

    // Prefer the transport's real GUID for routing. The recipient-shaped ID is
    // only a provisional local identity created before the engine knows the chat.
    // Among real chats, route to the most recently active one. A metadata-only
    // replay carries no message time, so it cannot move the route; ties keep
    // the route stored before this pass, then the incoming row, then ID order.
    let previous_route = records
        .iter()
        .find(|row| row.id == canonical.id)
        .map(|row| row.remote_id.as_str());
    if let Some(route) = candidates
        .iter()
        .filter(|row| row.id.value() != synthetic_id)
        .max_by(|left, right| {
            left.last_message_at
                .cmp(&right.last_message_at)
                .then_with(|| {
                    (Some(left.remote_id.as_str()) == previous_route)
                        .cmp(&(Some(right.remote_id.as_str()) == previous_route))
                })
                .then_with(|| (left.id == incoming.id).cmp(&(right.id == incoming.id)))
                .then_with(|| right.id.value().cmp(left.id.value()))
        })
    {
        canonical.remote_id = route.remote_id.clone();
    }

    canonical.created_at = candidates
        .iter()
        .map(|row| row.created_at)
        .filter(|value| *value > 0)
        .min()
        .unwrap_or_default();
    canonical.last_message_at = candidates
        .iter()
        .filter_map(|row| row.last_message_at)
        .max();
    if canonical.title.is_none() {
        canonical.title = candidates.iter().find_map(|row| row.title.clone());
    }
    let mut participants = Vec::<Participant>::new();
    for participant in candidates.iter().flat_map(|row| &row.participants) {
        let mut participant = participant.clone();
        if let Some(handle) = canonical_handle(&participant.handle) {
            participant.handle = handle;
        }
        if let Some(existing) = participants.iter_mut().find(|item| {
            item.is_me == participant.is_me && same_direct_handle(&item.handle, &participant.handle)
        }) {
            if existing.display_name.is_none() {
                existing.display_name = participant.display_name.clone();
            }
        } else {
            participants.push(participant);
        }
    }
    if !participants.is_empty() {
        canonical.participants = participants;
    }

    let added = canonical.aliases.len().saturating_sub(old_alias_count);
    for row in &mut candidates {
        if row.id != canonical.id {
            // Alias source rows stay intact, including their history, but do not
            // point back to the canonical row and create an alias cycle.
            row.aliases.clear();
            write_conversation(&tx, row)?;
        }
    }
    write_conversation(&tx, &canonical)?;
    tx.commit()?;
    Ok((canonical, added))
}

/// Every conversation ID a send could use to reach the chat whose identity
/// the incoming row conflicted with: the rejected ID, the stored row it
/// matched, that row's canonical row, and all their aliases. Sorted, unique.
pub fn identity_conflict_block_ids(
    store: &EncryptedStore,
    incoming: &Conversation,
) -> Result<Vec<ConversationId>, StoreError> {
    let records = stored_conversations(&store._connection)?;
    let mut ids = BTreeMap::<String, ConversationId>::new();
    ids.insert(stable_id(&incoming.id)?, incoming.id.clone());
    // Two passes: the matched rows, then any canonical row aliasing them.
    for _ in 0..2 {
        let current = ids.values().cloned().collect::<Vec<_>>();
        for row in &records {
            if current
                .iter()
                .any(|id| &row.id == id || row.aliases.contains(id))
            {
                ids.insert(stable_id(&row.id)?, row.id.clone());
                for alias in &row.aliases {
                    ids.insert(stable_id(alias)?, alias.clone());
                }
            }
        }
    }
    Ok(ids.into_values().collect())
}

/// Bounded shape of a rejected identity, for the daemon log. Only kinds,
/// counts and the match type: never IDs, handles, titles or content.
pub fn identity_conflict_shape(
    store: &EncryptedStore,
    incoming: &Conversation,
) -> Result<String, StoreError> {
    fn kind(conversation: &Conversation) -> &'static str {
        match conversation.kind {
            ConversationKind::Direct => "direct",
            ConversationKind::Group => "group",
        }
    }
    fn remote_keys(conversation: &Conversation) -> Vec<String> {
        let mut keys = conversation
            .participants
            .iter()
            .filter(|participant| !participant.is_me)
            .filter_map(|participant| handle_key(&participant.handle))
            .collect::<Vec<_>>();
        keys.sort();
        keys.dedup();
        keys
    }
    let records = stored_conversations(&store._connection)?;
    let exact = records.iter().find(|row| row.id == incoming.id);
    let via_alias = records
        .iter()
        .find(|row| row.id != incoming.id && row.aliases.contains(&incoming.id));
    let (matched, stored) = match (exact, via_alias) {
        (Some(row), _) => ("exact_id", Some(row)),
        (None, Some(row)) => ("alias", Some(row)),
        (None, None) => ("none", None),
    };
    let incoming_remote = remote_keys(incoming);
    let mut shape = format!(
        "kind={} listed={} remote={} match={matched}",
        kind(incoming),
        incoming.participants.len(),
        incoming_remote.len(),
    );
    if let Some(stored) = stored {
        let stored_remote = remote_keys(stored);
        let shared = incoming_remote
            .iter()
            .filter(|key| stored_remote.contains(key))
            .count();
        shape.push_str(&format!(
            " stored_kind={} stored_listed={} stored_remote={} stored_aliases={} shared_remote={shared}",
            kind(stored),
            stored.participants.len(),
            stored_remote.len(),
            stored.aliases.len(),
        ));
        // Which side's peer the direct chat ID itself names, and the handle
        // kinds involved: evidence for a different-recipient conflict, still
        // reported only as kinds and flags.
        let named = |conversation: &Conversation| id_names(&incoming.id, conversation);
        shape.push_str(&format!(
            " handles={} stored_handles={} id_names_incoming={} id_names_stored={}",
            handle_kinds(incoming),
            handle_kinds(stored),
            named(incoming),
            named(stored),
        ));
        if let (Some(left), Some(right)) = (single_remote(incoming), single_remote(stored)) {
            shape.push(' ');
            shape.push_str(&pair_evidence(left.value(), right.value()));
        }
    }
    Ok(shape)
}

/// The one participant not marked as ours, if there is exactly one.
fn single_remote(conversation: &Conversation) -> Option<&Handle> {
    let mut remote = conversation
        .participants
        .iter()
        .filter(|participant| !participant.is_me);
    let only = remote.next()?;
    remote.next().is_none().then_some(&only.handle)
}

/// Whether the direct chat ID names one of this conversation's peers: `yes`,
/// `no`, or `na` when the ID has no direct-chat peer part. Compares both the
/// identity key and the raw value (case-insensitively), so an opaque handle
/// that looks like a phone number is not misreported.
fn id_names(id: &ConversationId, conversation: &Conversation) -> &'static str {
    let Some((_, suffix)) = id.value().split_once(";-;") else {
        return "na";
    };
    let key = id_named_peer(id);
    let hit = conversation
        .participants
        .iter()
        .filter(|participant| !participant.is_me)
        .any(|participant| {
            participant.handle.value().eq_ignore_ascii_case(suffix)
                || (key.is_some() && handle_key(&participant.handle) == key)
        });
    if hit {
        "yes"
    } else {
        "no"
    }
}

/// Bounded comparison of two peer values, without the values themselves:
/// scheme label, digit-only flags, and whether they match ignoring case, after
/// stripping punctuation, or as a suffix of one another (at least 7 characters,
/// e.g. a country code). Scheme labels are short alphabetic prefixes only.
fn pair_evidence(left: &str, right: &str) -> String {
    fn scheme(value: &str) -> &str {
        match value.split_once(':') {
            Some((label, _))
                if !label.is_empty()
                    && label.len() <= 8
                    && label.chars().all(|c| c.is_ascii_alphabetic()) =>
            {
                label
            }
            Some(_) => "other",
            None => "none",
        }
    }
    fn body(value: &str) -> &str {
        match value.split_once(':') {
            Some((label, rest)) if scheme(value) == label => rest,
            _ => value,
        }
    }
    fn digits(value: &str) -> &'static str {
        let body = body(value).strip_prefix('+').unwrap_or(body(value));
        if !body.is_empty() && body.chars().all(|c| c.is_ascii_digit()) {
            "digits"
        } else {
            "mixed"
        }
    }
    fn normalized(value: &str) -> String {
        body(value)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    }
    fn flag(value: bool) -> &'static str {
        if value {
            "yes"
        } else {
            "no"
        }
    }
    let (left_norm, right_norm) = (normalized(left), normalized(right));
    let (short, long) = if left_norm.len() <= right_norm.len() {
        (&left_norm, &right_norm)
    } else {
        (&right_norm, &left_norm)
    };
    format!(
        "scheme={}/{} digits={}/{} same_ci={} same_normalized={} suffix_match={}",
        scheme(left),
        scheme(right),
        digits(left),
        digits(right),
        flag(left.eq_ignore_ascii_case(right)),
        flag(!left_norm.is_empty() && left_norm == right_norm),
        flag(short.len() >= 7 && long.ends_with(short.as_str())),
    )
}

/// Kinds of the participants not marked as ours, e.g. `email+tel`; `-` if none.
fn handle_kinds(conversation: &Conversation) -> String {
    let mut kinds = conversation
        .participants
        .iter()
        .filter(|participant| !participant.is_me)
        .map(|participant| match participant.handle.kind() {
            HandleKind::Email => "email",
            HandleKind::Tel => "tel",
            HandleKind::Opaque => "opaque",
        })
        .collect::<Vec<_>>();
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.is_empty() {
        "-".to_owned()
    } else {
        kinds.join("+")
    }
}

/// Identity key of the peer a direct chat ID names after its `;-;` separator.
/// Diagnostic evidence only; routing never parses chat IDs.
fn id_named_peer(id: &ConversationId) -> Option<String> {
    let (_, peer) = id.value().split_once(";-;")?;
    let kind = if peer.contains('@') {
        HandleKind::Email
    } else if peer.starts_with('+') || peer.chars().all(|c| c.is_ascii_digit()) {
        HandleKind::Tel
    } else {
        HandleKind::Opaque
    };
    handle_key(&Handle::new(kind, peer).ok()?)
}

/// Consolidate already-stored duplicate direct identities at startup/list time.
/// Rows and message records remain untouched; only the canonical row gains aliases.
pub fn reconcile_stored_direct_conversations(
    store: &mut EncryptedStore,
) -> Result<usize, StoreError> {
    let rows = stored_conversations(&store._connection)?;
    let mut groups = BTreeMap::<(String, String), Vec<Conversation>>::new();
    for row in &rows {
        let Some(handle) = direct_handle(row) else {
            continue;
        };
        let Some(identity) = handle_key(handle) else {
            continue;
        };
        groups
            .entry((row.id.transport().as_str().to_owned(), identity))
            .or_default()
            .push(row.clone());
    }

    let mut linked = 0usize;
    for group in groups.values_mut().filter(|group| group.len() > 1) {
        group.sort_by(|left, right| left.id.value().cmp(right.id.value()));
        let Some(handle) = group.first().and_then(direct_handle) else {
            continue;
        };
        let synthetic = synthetic_id(handle);
        let incoming = group
            .iter()
            .find(|row| row.id.value() != synthetic)
            .or_else(|| group.first())
            .cloned();
        if let Some(incoming) = incoming {
            linked = linked.saturating_add(
                reconcile_direct_conversation_with_records(store, &incoming, &rows)?.1,
            );
        }
    }
    Ok(linked)
}

/// How many direct-chat phone identities stored without a `+` end with the
/// digits of a stored `+` identity, so they may be one person written with and
/// without a country code. They are never linked, because supplying a country
/// code is a guess; the count only shows whether the case occurs. A count, not
/// identifiers, so it is safe to log.
pub fn unlinked_phone_forms(store: &EncryptedStore) -> Result<usize, StoreError> {
    let mut keys_by_transport: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in stored_conversations(&store._connection)? {
        let Some(key) = direct_handle(&row).and_then(handle_key) else {
            continue;
        };
        let Some(key) = key.strip_prefix("tel:").map(str::to_owned) else {
            continue;
        };
        keys_by_transport
            .entry(row.id.transport().as_str().to_owned())
            .or_default()
            .insert(key);
    }
    let mut total = 0;
    for keys in keys_by_transport.values() {
        let international = keys
            .iter()
            .filter_map(|key| key.strip_prefix('+'))
            .collect::<Vec<_>>();
        total += keys
            .iter()
            .filter(|key| !key.starts_with('+') && key.len() >= 7)
            .filter(|key| {
                international
                    .iter()
                    .any(|full| full.ends_with(key.as_str()))
            })
            .count();
    }
    Ok(total)
}

fn direct_handle(conversation: &Conversation) -> Option<&Handle> {
    if conversation.kind != ConversationKind::Direct {
        return None;
    }
    let mut remote = conversation
        .participants
        .iter()
        .filter(|participant| !participant.is_me)
        .map(|participant| &participant.handle);
    let handle = remote.next()?;
    if remote.any(|candidate| handle_key(candidate) != handle_key(handle)) {
        return None;
    }
    Some(handle)
}

/// Earlier sidecars classified a metadata row as a group when it listed more
/// than two addresses, so a direct chat listing one peer plus several of our
/// own addresses was stored as a group. Recognise only that exact shape: the
/// same row ID (not an alias), more than two listed addresses, and every
/// address not marked as ours resolving to the incoming direct recipient.
/// Anything else, including a group with that peer alone, remains a conflict.
fn is_legacy_count_misclassified_direct(
    stored: &Conversation,
    incoming: &Conversation,
    incoming_identity: &str,
) -> bool {
    if stored.kind != ConversationKind::Group
        || incoming.kind != ConversationKind::Direct
        || stored.id != incoming.id
        || stored.participants.len() <= 2
    {
        return false;
    }
    let mut remote = stored
        .participants
        .iter()
        .filter(|participant| !participant.is_me)
        .peekable();
    remote.peek().is_some()
        && remote.all(|participant| {
            handle_key(&participant.handle).as_deref() == Some(incoming_identity)
        })
}

/// The mirror of [`is_legacy_count_misclassified_direct`]. A group listing that
/// omits our own addresses shows two peers, which the legacy count rule
/// (`> 2` addresses means group) stored as a direct chat. Such a row can never
/// have been a valid direct chat: it names two distinct peers, so it has no
/// direct recipient and was never linked. Recognise only that exact shape: the
/// same row ID, no aliases, at most two listed addresses, at least two distinct
/// peers, and exactly the incoming group's peers. The existing row is then
/// relabelled in place; anything else remains a conflict.
fn is_legacy_count_misclassified_group(stored: &Conversation, incoming: &Conversation) -> bool {
    if stored.kind != ConversationKind::Direct
        || incoming.kind != ConversationKind::Group
        || stored.id != incoming.id
        || !stored.aliases.is_empty()
        || stored.participants.len() > 2
    {
        return false;
    }
    let stored_peers = remote_identity_keys(stored);
    stored_peers.len() >= 2 && stored_peers == remote_identity_keys(incoming)
}

/// Sorted, deduplicated identity keys of the participants not marked as ours.
/// A participant whose handle cannot be keyed makes the set unusable.
fn remote_identity_keys(conversation: &Conversation) -> Vec<String> {
    let mut keys = Vec::new();
    for participant in conversation.participants.iter().filter(|p| !p.is_me) {
        match handle_key(&participant.handle) {
            Some(key) => keys.push(key),
            None => return Vec::new(),
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

fn same_direct_handle(left: &Handle, right: &Handle) -> bool {
    matches!((handle_key(left), handle_key(right)), (Some(left), Some(right)) if left == right)
}

pub(crate) fn direct_conversation_matches(conversation: &Conversation, handle: &Handle) -> bool {
    direct_handle(conversation).is_some_and(|candidate| same_direct_handle(candidate, handle))
}

fn canonical_handle(handle: &Handle) -> Option<Handle> {
    match handle.kind() {
        HandleKind::Tel => Handle::new(
            HandleKind::Tel,
            handle_key(handle)?.strip_prefix("tel:")?.to_owned(),
        )
        .ok(),
        HandleKind::Email | HandleKind::Opaque => Some(handle.clone()),
    }
}

fn handle_key(handle: &Handle) -> Option<String> {
    let value = match handle.kind() {
        HandleKind::Email => format!("email:{}", handle.value()),
        // The engine's chat listing names phone participants without the
        // `tel:` scheme, so they arrive as opaque handles. The exact same
        // number is still the same person, or a listed chat never links to
        // the chat carrying its messages.
        HandleKind::Opaque => {
            phone_key(handle.value()).unwrap_or_else(|| format!("opaque:{}", handle.value()))
        }
        HandleKind::Tel => phone_key(handle.value())?,
    };
    Some(value)
}

/// Identity key of a phone number: digits and an optional leading `+`, with
/// display punctuation removed. Exact: a missing `+` or country code is never
/// supplied, so `15550000001` and `+15550000001` stay different identities.
fn phone_key(value: &str) -> Option<String> {
    let mut normalized = String::new();
    let mut digits = 0usize;
    for (index, character) in value.chars().enumerate() {
        if character.is_ascii_digit() {
            digits += 1;
            normalized.push(character);
        } else if character == '+' && index == 0 {
            normalized.push(character);
        } else if character.is_whitespace() || "().-".contains(character) {
            continue;
        } else {
            return None;
        }
    }
    (digits > 0).then(|| format!("tel:{normalized}"))
}

fn synthetic_id(handle: &Handle) -> String {
    let recipient = match handle.kind() {
        HandleKind::Email => format!("mailto:{}", handle.value()),
        HandleKind::Tel => format!(
            "tel:{}",
            handle_key(handle)
                .unwrap_or_default()
                .trim_start_matches("tel:")
        ),
        HandleKind::Opaque => handle.value().to_owned(),
    };
    format!("iMessage;-;{recipient}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::KEY_BYTES;
    use bloom_domain::{
        ConversationId, DeliveryState, Message, MessageId, MessagePart, Participant, TransportId,
    };
    use std::fs;

    fn setup() -> (tempfile::TempDir, EncryptedStore) {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        fs::create_dir(&private).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let store =
            EncryptedStore::open_with_key(private.join("store.db"), &[47; KEY_BYTES]).unwrap();
        (dir, store)
    }

    fn direct(
        id: &str,
        remote_id: &str,
        recipient: &str,
        kind: HandleKind,
        last: Option<i64>,
    ) -> Conversation {
        let transport = TransportId::new("openbubbles").unwrap();
        Conversation {
            id: ConversationId::new(transport, id).unwrap(),
            remote_id: remote_id.to_owned(),
            kind: ConversationKind::Direct,
            title: None,
            participants: vec![Participant {
                handle: Handle::new(kind, recipient).unwrap(),
                display_name: None,
                is_me: false,
            }],
            created_at: 10,
            last_message_at: last,
            aliases: Vec::new(),
            preview: None,
        }
    }

    fn message(conversation: &Conversation, id: &str, at: i64, body: &str) -> Message {
        Message::new(
            MessageId::new(conversation.id.transport().clone(), id).unwrap(),
            conversation.id.clone(),
            None,
            Handle::new(HandleKind::Email, "person@example.test").unwrap(),
            vec![MessagePart::Text(body.to_owned())],
            at,
            None,
            DeliveryState::Delivered,
            false,
            None,
            Vec::new(),
            None,
        )
        .unwrap()
    }

    /// Two real chats for one peer and no recipient-shaped row, as the cloud
    /// listing reports for `any;-;` plus `SMS;-;` GUIDs.
    fn two_engine_rows() -> (Conversation, Conversation) {
        let older = direct(
            "any;-;+15550000001",
            "any;-;+15550000001",
            "+15550000001",
            HandleKind::Tel,
            Some(10),
        );
        let newer = direct(
            "SMS;-;+15550000001",
            "SMS;-;+15550000001",
            "+15550000001",
            HandleKind::Tel,
            Some(20),
        );
        (older, newer)
    }

    /// A metadata-listing replay of a row: no message time, as sync emits it.
    fn replay(row: &Conversation) -> Conversation {
        let mut replay = row.clone();
        replay.created_at = 0;
        replay.last_message_at = None;
        replay
    }

    #[test]
    fn canonical_and_route_stay_stable_across_metadata_replays() {
        let (_dir, mut store) = setup();
        let (older, newer) = two_engine_rows();
        super::super::conversations::upsert_conversation(&mut store, &older).unwrap();
        super::super::conversations::upsert_conversation(&mut store, &newer).unwrap();

        let (first, added) = reconcile_direct_conversation(&mut store, &replay(&older)).unwrap();
        assert_eq!(added, 1, "the first pass links the sibling once");
        for _ in 0..3 {
            for incoming in [&older, &newer] {
                let (canonical, added) =
                    reconcile_direct_conversation(&mut store, &replay(incoming)).unwrap();
                assert_eq!(canonical.id, first.id, "canonical must not rotate");
                assert_eq!(added, 0, "an existing link is not reported again");
                assert_eq!(
                    canonical.remote_id, newer.remote_id,
                    "a replay cannot move the route off the most recent chat"
                );
            }
            assert_eq!(
                reconcile_stored_direct_conversations(&mut store).unwrap(),
                0
            );
        }
        // Both rows stay stored; the listing shows the one canonical thread.
        assert_eq!(stored_conversations(&store._connection).unwrap().len(), 2);
        let rows = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, first.id);
        assert_eq!(rows[0].aliases.len(), 1);
    }

    #[test]
    fn a_new_message_moves_the_route_to_its_chat_without_rotating_canonical() {
        let (_dir, mut store) = setup();
        let (older, newer) = two_engine_rows();
        super::super::conversations::upsert_conversation(&mut store, &older).unwrap();
        super::super::conversations::upsert_conversation(&mut store, &newer).unwrap();
        let (first, _) = reconcile_direct_conversation(&mut store, &replay(&newer)).unwrap();
        assert_eq!(first.remote_id, newer.remote_id);

        let mut arrival = older.clone();
        arrival.last_message_at = Some(30);
        let (canonical, added) = reconcile_direct_conversation(&mut store, &arrival).unwrap();
        assert_eq!(canonical.id, first.id);
        assert_eq!(added, 0);
        assert_eq!(
            canonical.remote_id, older.remote_id,
            "reply where it arrived"
        );

        let (again, _) = reconcile_direct_conversation(&mut store, &replay(&newer)).unwrap();
        assert_eq!(again.remote_id, older.remote_id, "a later replay keeps it");
    }

    fn peer(value: &str) -> Participant {
        Participant {
            handle: Handle::new(HandleKind::Email, value).unwrap(),
            display_name: None,
            is_me: false,
        }
    }

    /// A three-person group whose listing omits our own address, as the legacy
    /// count rule stored it: two peers, labelled direct.
    fn legacy_direct_group(id: &str, peers: &[&str]) -> Conversation {
        let mut row = direct(id, id, peers[0], HandleKind::Email, Some(10));
        row.participants = peers.iter().map(|value| peer(value)).collect();
        row
    }

    fn as_group(row: &Conversation) -> Conversation {
        let mut group = row.clone();
        group.kind = ConversationKind::Group;
        group.last_message_at = None;
        group
    }

    #[test]
    fn legacy_count_misclassified_group_is_relabelled_group_with_history() {
        let (_dir, mut store) = setup();
        let stored = legacy_direct_group(
            "iMessage;+;chat-2",
            &["one@example.test", "two@example.test"],
        );
        super::super::conversations::upsert_conversation(&mut store, &stored).unwrap();
        super::super::messages::upsert_message(
            &mut store,
            &message(&stored, "kept-2", 20, "synthetic group history"),
        )
        .unwrap();

        let (result, linked) =
            reconcile_direct_conversation(&mut store, &as_group(&stored)).unwrap();
        assert_eq!(linked, 0, "nothing is linked or merged");
        assert_eq!(result.kind, ConversationKind::Group);
        let rows = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, stored.id);
        assert_eq!(rows[0].kind, ConversationKind::Group);
        assert_eq!(rows[0].participants, stored.participants);
        let history = super::super::messages::history(&store, &rows[0].id, 50).unwrap();
        assert_eq!(history.len(), 1, "history stays attached to the chat");
    }

    #[test]
    fn legacy_group_relabel_refuses_any_other_direct_shape() {
        let conflict = "conversation identity conflict: incoming group matches stored direct";
        let cases: [(&str, Conversation, Conversation); 4] = [
            {
                // A different peer set in the listing.
                let stored = legacy_direct_group("g-a", &["one@example.test", "two@example.test"]);
                let mut incoming = as_group(&stored);
                incoming.participants[1] = peer("three@example.test");
                ("different peers", stored, incoming)
            },
            {
                // The stored row was already linked into a thread.
                let mut stored =
                    legacy_direct_group("g-b", &["one@example.test", "two@example.test"]);
                stored
                    .aliases
                    .push(ConversationId::new(stored.id.transport().clone(), "g-b-old").unwrap());
                let incoming = as_group(&stored);
                ("has aliases", stored, incoming)
            },
            {
                // A valid one-peer direct chat: never relabelled.
                let stored = legacy_direct_group("g-c", &["one@example.test"]);
                let incoming = as_group(&stored);
                ("valid direct", stored, incoming)
            },
            {
                // More than two listed addresses was never a count-rule direct.
                let stored = legacy_direct_group(
                    "g-d",
                    &["one@example.test", "two@example.test", "three@example.test"],
                );
                let incoming = as_group(&stored);
                ("three listed", stored, incoming)
            },
        ];
        for (label, stored, incoming) in cases {
            let (_dir, mut store) = setup();
            super::super::conversations::upsert_conversation(&mut store, &stored).unwrap();
            let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
            assert_eq!(error.to_string(), conflict, "{label}");
            let rows = stored_conversations(&store._connection).unwrap();
            assert_eq!(rows, vec![stored], "{label}: stored row unchanged");
        }
    }

    #[test]
    fn different_recipient_shape_reports_which_peer_the_chat_id_names() {
        let (_dir, mut store) = setup();
        let stored = direct(
            "iMessage;-;new@example.test",
            "iMessage;-;new@example.test",
            "old@example.test",
            HandleKind::Email,
            Some(10),
        );
        super::super::conversations::upsert_conversation(&mut store, &stored).unwrap();
        let mut incoming = stored.clone();
        incoming.participants = vec![peer("new@example.test")];
        let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: different direct recipient"
        );
        let shape = identity_conflict_shape(&store, &incoming).unwrap();
        assert!(
            shape.ends_with(
                "shared_remote=0 handles=email stored_handles=email \
                 id_names_incoming=yes id_names_stored=no scheme=none/none \
                 digits=mixed/mixed same_ci=no same_normalized=no suffix_match=no"
            ),
            "{shape}"
        );
        assert!(!shape.contains("example") && !shape.contains('@'));
    }

    fn opaque_direct(id: &str, value: &str) -> Conversation {
        let mut row = direct(
            id,
            id,
            "placeholder@example.test",
            HandleKind::Email,
            Some(10),
        );
        row.participants = vec![Participant {
            handle: Handle::new(HandleKind::Opaque, value).unwrap(),
            display_name: None,
            is_me: false,
        }];
        row
    }

    #[test]
    fn opaque_pair_evidence_without_values() {
        let cases = [
            // A raw number with and without a country code, stored as opaque.
            (
                "iMessage;-;+15550001234",
                "5550001234",
                "+15550001234",
                "handles=opaque stored_handles=opaque id_names_incoming=yes \
                 id_names_stored=no scheme=none/none digits=digits/digits same_ci=no \
                 same_normalized=no suffix_match=yes",
            ),
            // The same business identifier with different case and punctuation.
            (
                "iMessage;-;urn:biz:abc-123-def",
                "urn:biz:ABC123DEF",
                "urn:biz:abc-123-def",
                "handles=opaque stored_handles=opaque id_names_incoming=yes \
                 id_names_stored=no scheme=urn/urn digits=mixed/mixed same_ci=no \
                 same_normalized=yes suffix_match=yes",
            ),
        ];
        for (id, stored_value, incoming_value, expected) in cases {
            let (_dir, mut store) = setup();
            let stored = opaque_direct(id, stored_value);
            super::super::conversations::upsert_conversation(&mut store, &stored).unwrap();
            let incoming = opaque_direct(id, incoming_value);
            let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
            assert_eq!(
                error.to_string(),
                "conversation identity conflict: different direct recipient"
            );
            let shape = identity_conflict_shape(&store, &incoming).unwrap();
            assert!(shape.ends_with(expected), "{shape}");
            for secret in ["555", "abc", "ABC", "biz:", "def"] {
                assert!(!shape.contains(secret), "shape leaked {secret:?}: {shape}");
            }
        }
    }

    #[test]
    fn conflict_shape_reports_counts_and_match_without_identifiers() {
        let (_dir, mut store) = setup();
        // A group GUID that an earlier listing stored as a direct chat and that
        // was then linked as an alias of the peer's direct thread.
        let mut thread = direct(
            "iMessage;-;person@example.test",
            "iMessage;-;person@example.test",
            "person@example.test",
            HandleKind::Email,
            Some(10),
        );
        let group_id =
            ConversationId::new(thread.id.transport().clone(), "iMessage;+;chat-1").unwrap();
        thread.aliases.push(group_id.clone());
        super::super::conversations::upsert_conversation(&mut store, &thread).unwrap();
        let mut incoming = thread.clone();
        incoming.id = group_id;
        incoming.remote_id = "iMessage;+;chat-1".to_owned();
        incoming.kind = ConversationKind::Group;
        incoming.aliases.clear();
        incoming.participants.push(Participant {
            handle: Handle::new(HandleKind::Email, "me@example.test").unwrap(),
            display_name: None,
            is_me: true,
        });

        let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: incoming group matches stored direct"
        );
        let shape = identity_conflict_shape(&store, &incoming).unwrap();
        assert_eq!(
            shape,
            "kind=group listed=2 remote=1 match=alias stored_kind=direct stored_listed=1 \
             stored_remote=1 stored_aliases=1 shared_remote=1 handles=email \
             stored_handles=email id_names_incoming=na id_names_stored=na \
             scheme=none/none digits=mixed/mixed same_ci=yes same_normalized=yes \
             suffix_match=yes"
        );
        for secret in ["example", "@", "chat-1", "iMessage", "person"] {
            assert!(!shape.contains(secret), "shape leaked {secret:?}");
        }
    }

    #[test]
    fn direct_guid_links_only_exact_normalized_participant_and_preserves_rows() {
        let (_dir, mut store) = setup();
        let local = direct(
            "iMessage;-;mailto:person@example.test",
            "iMessage;-;mailto:person@example.test",
            "person@example.test",
            HandleKind::Email,
            Some(20),
        );
        let engine = direct(
            "iMessage;-;person@example.test",
            "iMessage;-;person@example.test",
            "person@example.test",
            HandleKind::Email,
            Some(30),
        );
        let other = direct(
            "iMessage;-;other@example.test",
            "iMessage;-;other@example.test",
            "other@example.test",
            HandleKind::Email,
            Some(40),
        );
        super::super::conversations::upsert_conversation(&mut store, &local).unwrap();
        super::super::conversations::upsert_conversation(&mut store, &engine).unwrap();
        super::super::conversations::upsert_conversation(&mut store, &other).unwrap();
        let local_message = message(&local, "outbound", 25, "outbound history");
        let engine_message = message(&engine, "inbound", 35, "inbound history");
        crate::store::ingest_inbound(&mut store, &local, &local_message).unwrap();
        crate::store::ingest_inbound(&mut store, &engine, &engine_message).unwrap();

        let linked = reconcile_stored_direct_conversations(&mut store).unwrap();
        assert_eq!(linked, 1);
        let conversations = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(conversations.len(), 2);
        let canonical = conversations
            .iter()
            .find(|conversation| conversation.id == local.id)
            .unwrap();
        assert_eq!(canonical.remote_id, engine.remote_id);
        assert_eq!(canonical.aliases, vec![engine.id.clone()]);
        assert_eq!(canonical.last_message_at, Some(35));
        assert!(
            super::super::conversations::get_conversation(&store, &engine.id)
                .unwrap()
                .is_some_and(|resolved| resolved.id == local.id)
        );
        let history = crate::store::history(&store, &local.id, 10).unwrap();
        assert_eq!(history.len(), 2);
        assert!(history
            .iter()
            .all(|message| message.conversation_id() == &local.id));
        assert_eq!(
            history[0].parts(),
            &[MessagePart::Text("outbound history".into())]
        );
        assert_eq!(
            history[1].parts(),
            &[MessagePart::Text("inbound history".into())]
        );

        let replay = crate::store::remap_message(&engine_message, &local.id).unwrap();
        let (outcome, _) = crate::store::ingest_inbound(&mut store, canonical, &replay).unwrap();
        assert_eq!(outcome, crate::store::MessageUpsertOutcome::Unchanged);
        assert_eq!(
            crate::store::history(&store, &local.id, 10).unwrap().len(),
            2
        );
        assert_eq!(
            reconcile_stored_direct_conversations(&mut store).unwrap(),
            0
        );

        let database = store.path().to_path_buf();
        drop(store);
        let reopened = EncryptedStore::open_with_key(database, &[47; KEY_BYTES]).unwrap();
        assert_eq!(
            super::super::conversations::list_conversations(&reopened)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            crate::store::history(&reopened, &local.id, 10)
                .unwrap()
                .len(),
            2
        );
        assert!(
            super::super::conversations::get_conversation(&reopened, &engine.id)
                .unwrap()
                .is_some_and(|resolved| resolved.id == local.id)
        );
    }

    #[test]
    fn groups_and_different_handle_kinds_are_never_linked() {
        let (_dir, mut store) = setup();
        let local = direct("local", "local", "+15550000001", HandleKind::Tel, None);
        let mut group = direct(
            "group-guid",
            "group-guid",
            "+15550000001",
            HandleKind::Tel,
            None,
        );
        group.kind = ConversationKind::Group;
        // A bare number missing the `+` is a different identity: supplying it
        // would be a guess.
        let opaque = direct(
            "opaque-guid",
            "opaque-guid",
            "15550000001",
            HandleKind::Opaque,
            None,
        );
        let mut other_transport = direct(
            "other-transport-guid",
            "other-transport-guid",
            "+15550000001",
            HandleKind::Tel,
            None,
        );
        other_transport.id = ConversationId::new(
            TransportId::new("another-transport").unwrap(),
            "other-transport-guid",
        )
        .unwrap();
        super::super::conversations::upsert_conversation(&mut store, &local).unwrap();
        reconcile_direct_conversation(&mut store, &group).unwrap();
        reconcile_direct_conversation(&mut store, &opaque).unwrap();
        reconcile_direct_conversation(&mut store, &other_transport).unwrap();
        assert_eq!(
            super::super::conversations::list_conversations(&store)
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn direct_refresh_distinguishes_stored_group_and_unresolved_recipient() {
        let (_dir, mut store) = setup();
        let incoming = direct(
            "engine-guid",
            "engine-guid",
            "person@example.test",
            HandleKind::Email,
            Some(10),
        );
        let mut existing = incoming.clone();
        existing.kind = ConversationKind::Group;
        super::super::conversations::upsert_conversation(&mut store, &existing).unwrap();
        let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: incoming direct matches stored group"
        );

        existing.kind = ConversationKind::Direct;
        existing.participants.clear();
        super::super::conversations::upsert_conversation(&mut store, &existing).unwrap();
        let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: stored direct recipient is unresolved"
        );
        assert_eq!(
            super::super::conversations::list_conversations(&store).unwrap(),
            vec![existing]
        );
    }

    /// A metadata row as the legacy count rule stored it: one peer plus two of
    /// our own addresses, labelled a group.
    fn legacy_group(id: &str, remote: &[&str]) -> Conversation {
        let mut row = direct(id, id, remote[0], HandleKind::Email, Some(10));
        row.kind = ConversationKind::Group;
        row.participants = remote
            .iter()
            .map(|value| Participant {
                handle: Handle::new(HandleKind::Email, *value).unwrap(),
                display_name: None,
                is_me: false,
            })
            .chain([
                Participant {
                    handle: Handle::new(HandleKind::Email, "me@example.test").unwrap(),
                    display_name: None,
                    is_me: true,
                },
                Participant {
                    handle: Handle::new(HandleKind::Tel, "+15550000000").unwrap(),
                    display_name: None,
                    is_me: true,
                },
            ])
            .collect();
        row
    }

    #[test]
    fn legacy_count_misclassified_group_is_relabelled_direct_with_history() {
        let (_dir, mut store) = setup();
        let stored = legacy_group("iMessage;-;person@example.test", &["person@example.test"]);
        super::super::conversations::upsert_conversation(&mut store, &stored).unwrap();
        super::super::messages::upsert_message(
            &mut store,
            &message(&stored, "kept-1", 20, "synthetic history"),
        )
        .unwrap();
        let mut incoming = stored.clone();
        incoming.kind = ConversationKind::Direct;

        let (canonical, _) = reconcile_direct_conversation(&mut store, &incoming).unwrap();
        assert_eq!(canonical.kind, ConversationKind::Direct);
        let rows = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(rows.len(), 1, "no second row is created");
        assert_eq!(rows[0].kind, ConversationKind::Direct);
        assert_eq!(rows[0].participants, stored.participants);
        let history = super::super::messages::history(&store, &rows[0].id, 50).unwrap();
        assert_eq!(history.len(), 1, "history stays attached to the chat");
    }

    #[test]
    fn legacy_relabel_refuses_any_other_group_shape() {
        let incoming_for = |row: &Conversation, peer: &str| {
            let mut incoming = direct(
                row.id.value(),
                row.id.value(),
                peer,
                HandleKind::Email,
                Some(10),
            );
            incoming.participants = row.participants.clone();
            incoming.participants[0] = Participant {
                handle: Handle::new(HandleKind::Email, peer).unwrap(),
                display_name: None,
                is_me: false,
            };
            incoming
        };
        // Two distinct remote members: a real group.
        let (_dir, mut store) = setup();
        let two = legacy_group("chat-two", &["person@example.test", "other@example.test"]);
        super::super::conversations::upsert_conversation(&mut store, &two).unwrap();
        let mut incoming = incoming_for(&two, "person@example.test");
        incoming.participants.remove(1);
        let error = reconcile_direct_conversation(&mut store, &incoming).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: incoming direct matches stored group"
        );

        // Same shape, but the stored peer differs from the incoming recipient.
        let (_dir, mut store) = setup();
        let other = legacy_group("chat-other", &["other@example.test"]);
        super::super::conversations::upsert_conversation(&mut store, &other).unwrap();
        let incoming = incoming_for(&other, "person@example.test");
        assert!(reconcile_direct_conversation(&mut store, &incoming).is_err());

        // Matched only through an alias, not the exact row ID.
        let (_dir, mut store) = setup();
        let mut aliased = legacy_group("chat-canonical", &["person@example.test"]);
        let alias = ConversationId::new(aliased.id.transport().clone(), "chat-alias").unwrap();
        aliased.aliases.push(alias.clone());
        super::super::conversations::upsert_conversation(&mut store, &aliased).unwrap();
        let mut incoming = incoming_for(&aliased, "person@example.test");
        incoming.id = alias;
        assert!(reconcile_direct_conversation(&mut store, &incoming).is_err());
        assert_eq!(
            super::super::conversations::list_conversations(&store).unwrap(),
            vec![aliased],
            "a refused relabel leaves the stored row untouched"
        );
    }

    #[test]
    fn mismatched_recipient_or_group_reuse_of_an_identity_fails_safely() {
        let (_dir, mut store) = setup();
        let existing = direct(
            "engine-guid",
            "engine-guid",
            "person@example.test",
            HandleKind::Email,
            Some(10),
        );
        super::super::conversations::upsert_conversation(&mut store, &existing).unwrap();

        let different = direct(
            "engine-guid",
            "engine-guid",
            "other@example.test",
            HandleKind::Email,
            Some(20),
        );
        let error = reconcile_direct_conversation(&mut store, &different).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: different direct recipient"
        );
        let mut group = existing.clone();
        group.kind = ConversationKind::Group;
        let error = reconcile_direct_conversation(&mut store, &group).unwrap_err();
        assert_eq!(
            error.to_string(),
            "conversation identity conflict: incoming group matches stored direct"
        );
        let rows = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(rows, vec![existing]);
    }

    #[test]
    fn bulk_reconcile_handles_each_independent_group() {
        let (_dir, mut store) = setup();
        for index in 0..25 {
            let handle = format!("+1555{index:07}");
            let first = format!("iMessage;-;{handle}");
            let second = format!("iMessage;-;{handle}-engine");
            super::super::conversations::upsert_conversation(
                &mut store,
                &direct(&first, &first, &handle, HandleKind::Tel, Some(index)),
            )
            .unwrap();
            super::super::conversations::upsert_conversation(
                &mut store,
                &direct(&second, &second, &handle, HandleKind::Tel, Some(index)),
            )
            .unwrap();
        }

        assert_eq!(
            reconcile_stored_direct_conversations(&mut store).unwrap(),
            25
        );
        let conversations = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(conversations.len(), 25);
        assert!(conversations.iter().all(|row| row.aliases.len() == 1));
        assert_eq!(
            reconcile_stored_direct_conversations(&mut store).unwrap(),
            0
        );
    }

    #[test]
    fn phone_formatting_normalizes_but_plus_and_digits_remain_exact() {
        assert_eq!(
            handle_key(&Handle::new(HandleKind::Tel, "+1 (555) 000-0001").unwrap()),
            Some("tel:+15550000001".into())
        );
        assert_ne!(
            handle_key(&Handle::new(HandleKind::Tel, "+15550000001").unwrap()),
            handle_key(&Handle::new(HandleKind::Tel, "15550000001").unwrap())
        );
        assert_ne!(
            handle_key(&Handle::new(HandleKind::Email, "a@example.test").unwrap()),
            handle_key(&Handle::new(HandleKind::Opaque, "a@example.test").unwrap())
        );
    }

    #[test]
    fn a_bare_phone_number_is_the_same_identity_as_its_tel_form() {
        let tel = handle_key(&Handle::new(HandleKind::Tel, "+15550000001").unwrap());
        for bare in ["+15550000001", "+1 (555) 000-0001"] {
            assert_eq!(
                handle_key(&Handle::new(HandleKind::Opaque, bare).unwrap()),
                tel,
                "{bare}"
            );
        }
        // Exact only: a missing `+` or country code is never supplied.
        for different in ["15550000001", "5550000001"] {
            assert_ne!(
                handle_key(&Handle::new(HandleKind::Opaque, different).unwrap()),
                tel,
                "{different}"
            );
        }
        // Anything not shaped like a phone number keeps its opaque identity.
        for opaque in ["urn:biz:abc-123", "+1555x0000001", "chat-1"] {
            assert_eq!(
                handle_key(&Handle::new(HandleKind::Opaque, opaque).unwrap()),
                Some(format!("opaque:{opaque}")),
            );
        }
    }

    #[test]
    fn a_listed_chat_with_a_bare_number_links_to_its_tel_chat_and_keeps_history() {
        let (_dir, mut store) = setup();
        let messages = direct(
            "iMessage;-;tel:+15550000021",
            "iMessage;-;tel:+15550000021",
            "+15550000021",
            HandleKind::Tel,
            Some(30),
        );
        let listed = direct(
            "any;-;+15550000021",
            "any;-;+15550000021",
            "+15550000021",
            HandleKind::Opaque,
            None,
        );
        // A different number missing its `+` must stay its own chat.
        let missing_plus = direct(
            "any;-;15550000022",
            "any;-;15550000022",
            "15550000022",
            HandleKind::Opaque,
            None,
        );
        let unrelated = direct(
            "iMessage;-;tel:+15550000022",
            "iMessage;-;tel:+15550000022",
            "+15550000022",
            HandleKind::Tel,
            Some(40),
        );
        for row in [&messages, &listed, &missing_plus, &unrelated] {
            super::super::conversations::upsert_conversation(&mut store, row).unwrap();
        }
        super::super::ingest::ingest_message(
            &mut store,
            &message(&messages, "m-1", 30, "synthetic hello"),
        )
        .unwrap();

        assert_eq!(
            reconcile_stored_direct_conversations(&mut store).unwrap(),
            1
        );
        let rows = super::super::conversations::list_conversations(&store).unwrap();
        assert_eq!(rows.len(), 3, "only the exact pair collapses: {rows:#?}");
        let linked = rows
            .iter()
            .find(|row| row.id == messages.id || row.aliases.contains(&messages.id))
            .expect("the message chat stays listed");
        assert!(
            linked.id == listed.id || linked.aliases.contains(&listed.id),
            "the listed bare-number chat links to the message chat"
        );
        assert_eq!(
            linked.remote_id, messages.remote_id,
            "sends route to the chat that carries the messages"
        );
        let history = super::super::messages::history_for_conversation(&store, linked, 10).unwrap();
        assert_eq!(history.len(), 1, "history is kept");
        for separate in [&missing_plus, &unrelated] {
            assert!(
                rows.iter()
                    .all(|row| row.id == separate.id || !row.aliases.contains(&separate.id)),
                "{} must not be linked",
                separate.id.value()
            );
        }
        assert_eq!(
            reconcile_stored_direct_conversations(&mut store).unwrap(),
            0
        );
        assert_eq!(
            unlinked_phone_forms(&store).unwrap(),
            1,
            "the pair differing by `+` is counted, never linked"
        );
    }

    #[test]
    fn unlinked_phone_forms_counts_only_within_one_transport() {
        let (_dir, mut store) = setup();
        let mut bare_cross = direct(
            "cross-bare",
            "cross-bare",
            "15550000031",
            HandleKind::Tel,
            None,
        );
        bare_cross.id =
            ConversationId::new(TransportId::new("transport-a").unwrap(), "cross-bare").unwrap();
        let mut plus_cross = direct(
            "cross-plus",
            "cross-plus",
            "+15550000031",
            HandleKind::Tel,
            None,
        );
        plus_cross.id =
            ConversationId::new(TransportId::new("transport-b").unwrap(), "cross-plus").unwrap();
        for row in [&bare_cross, &plus_cross] {
            super::super::conversations::upsert_conversation(&mut store, row).unwrap();
        }
        assert_eq!(
            unlinked_phone_forms(&store).unwrap(),
            0,
            "a bare number in one transport is not compared with a `+` number in another"
        );

        let bare_same = direct(
            "same-bare",
            "same-bare",
            "15550000032",
            HandleKind::Tel,
            None,
        );
        let plus_same = direct(
            "same-plus",
            "same-plus",
            "+15550000032",
            HandleKind::Tel,
            None,
        );
        for row in [&bare_same, &plus_same] {
            super::super::conversations::upsert_conversation(&mut store, row).unwrap();
        }
        assert_eq!(
            unlinked_phone_forms(&store).unwrap(),
            1,
            "a `+` and bare number in the same transport are still counted"
        );
    }
}
