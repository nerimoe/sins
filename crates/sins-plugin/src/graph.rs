//! Read-only view of the services, members, refs, connections, and topology on the bus.

use std::ffi::c_void;

use crate::control::Control;
use crate::{c_str, write_to_vec, Ctx, MergeMode, RefTransform, H};

/// The name that the members of the service `service` are known under: its own, up to a `/` in
/// it. What follows the `/` tells apart services that have their members under one name, each of
/// them there on its own, such as the controls of a cabinet on each part of it: `mai2/io` has
/// `mai2.p1_button1`, and `chuni/io` and `chuni/slider` have `chuni.ir1` and `chuni.slider.1.up`.
pub fn known_as(service: &str) -> &str {
    service.split_once('/').map_or(service, |(name, _)| name)
}

/// The full ID of the member `member` of `service`, which is what configuration, pages and
/// diagnostics name it by: `<name>.<member>`, see [`known_as`].
pub fn id_of(service: &str, member: &str) -> String {
    format!("{}.{member}", known_as(service))
}

/// That of `members` which has the full ID `full_id`. Names of services and of members both have
/// dots in them: where an ID can be read in more than one way, the longer name of a service
/// counts, so `a.b.c` is `c` of `a.b` before it is `b.c` of `a`.
pub fn resolve<'a>(full_id: &str, members: &'a [MemberInfo]) -> Option<&'a MemberInfo> {
    let named = |m: &&MemberInfo| {
        let name = known_as(&m.service);
        full_id.len() == name.len() + 1 + m.name.len()
            && full_id.starts_with(name)
            && full_id.as_bytes()[name.len()] == b'.'
            && full_id.ends_with(m.name.as_str())
    };
    // Of several, the first by the name of the service, which is how they are listed.
    members.iter().filter(named).min_by_key(|m| std::cmp::Reverse(known_as(&m.service).len()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    State,
    Hook,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceInfo {
    pub name: String,
    pub provider_id: u32,
    pub provider_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberInfo {
    pub service: String,
    pub name: String,
    pub kind: MemberKind,
    pub merge_mode: Option<MergeMode>,
    pub ref_target: Option<(String, String)>,
    pub transform: Option<RefTransform>,
    pub descriptor: Vec<u8>,
}

impl MemberInfo {
    /// The full ID used in configuration and diagnostics, see [`id_of`].
    pub fn id(&self) -> String {
        id_of(&self.service, &self.name)
    }

    /// Decodes the member's standard [`Control`] descriptor, if one is attached.
    pub fn control(&self) -> Option<Control> {
        Control::decode(&self.descriptor)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionInfo {
    pub id: u64,
    pub plugin_id: u32,
    pub plugin_name: String,
    pub via_service: String,
    pub via_member: String,
    pub label: String,
}

impl ConnectionInfo {
    /// The full ID of the member that it sets, see [`id_of`].
    pub fn via(&self) -> String {
        id_of(&self.via_service, &self.via_member)
    }
}

/// A plugin that hears a member: a subscriber of a state, or a handler of a hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenerInfo {
    pub plugin_id: u32,
    pub plugin_name: String,
    pub service: String,
    pub member: String,
}

/// Read-only view of the live bus graph obtained via [`Ctx::graph`].
#[derive(Clone, Copy)]
pub struct Graph(pub(crate) H);

/// A field of a line of `abi::Api::graph`, as it was before it was written there.
fn field(written: &str) -> String {
    let (mut out, mut chars) = (String::with_capacity(written.len()), written.chars());
    while let Some(c) = chars.next() {
        out.push(match (c, c == '\\') {
            (_, false) => c,
            (_, true) => match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some(other) => other,
                None => c,
            },
        });
    }
    out
}

fn hex(text: &str) -> Vec<u8> {
    let digits = |at: usize| u8::from_str_radix(text.get(at..at + 2)?, 16).ok();
    (0..text.len() / 2).filter_map(|n| digits(n * 2)).collect()
}

/// The lines of what sins writes (`abi::Api::graph`), each as its fields. A field that a line does
/// not have is empty, and one that a later sins has more is left out.
fn lines(text: &str) -> impl Iterator<Item = [String; 9]> + '_ {
    let fields = |line: &str| -> Vec<String> {
        let blank = std::iter::repeat_n(String::new(), 9);
        line.split('\t').map(field).chain(blank).take(9).collect()
    };
    text.lines().filter_map(move |line| fields(line).try_into().ok())
}

pub(crate) fn read_services(text: &str) -> Vec<ServiceInfo> {
    let service = |[name, id, provider_name, ..]: [String; 9]| {
        Some(ServiceInfo { name, provider_id: id.parse().ok()?, provider_name })
    };
    lines(text).filter_map(service).collect()
}

pub(crate) fn read_members(text: &str) -> Vec<MemberInfo> {
    let member = |line: [String; 9]| {
        let [service, name, kind, merge, ref_service, ref_member, transform, descriptor, ..] = line;
        let kind = if kind == "hook" { MemberKind::Hook } else { MemberKind::State };
        let mode = MergeMode::from_u32(merge.parse().unwrap_or_default());
        let is_ref = !ref_service.is_empty();
        MemberInfo {
            service,
            name,
            kind,
            merge_mode: (kind == MemberKind::State).then_some(mode),
            transform: is_ref.then(|| RefTransform::parse(&transform).unwrap_or_default()),
            ref_target: is_ref.then_some((ref_service, ref_member)),
            descriptor: hex(&descriptor),
        }
    };
    lines(text).map(member).collect()
}

pub(crate) fn read_connections(text: &str) -> Vec<ConnectionInfo> {
    let connection = |line: [String; 9]| {
        let [id, plugin_id, plugin_name, via_service, via_member, label, ..] = line;
        Some(ConnectionInfo {
            id: id.parse().ok()?,
            plugin_id: plugin_id.parse().ok()?,
            plugin_name,
            via_service,
            via_member,
            label,
        })
    };
    lines(text).filter_map(connection).collect()
}

pub(crate) fn read_listeners(text: &str) -> Vec<ListenerInfo> {
    let listener = |[plugin_id, plugin_name, service, member, ..]: [String; 9]| {
        Some(ListenerInfo { plugin_id: plugin_id.parse().ok()?, plugin_name, service, member })
    };
    lines(text).filter_map(listener).collect()
}

impl Graph {
    /// What sins has for `what`, as it writes it.
    fn text(&self, what: &str) -> String {
        let (what, mut out) = (c_str(what), Vec::new());
        let sink = &mut out as *mut Vec<u8> as *mut c_void;
        unsafe { (self.0.api().graph)(self.0 .0, what.as_ptr(), write_to_vec, sink) };
        String::from_utf8_lossy(&out).into_owned()
    }

    pub fn services(&self) -> Vec<ServiceInfo> {
        read_services(&self.text("services"))
    }

    pub fn members(&self, service: Option<&str>) -> Vec<MemberInfo> {
        read_members(&match service {
            Some(service) => self.text(&format!("members {service}")),
            None => self.text("members"),
        })
    }

    pub fn connections(&self) -> Vec<ConnectionInfo> {
        read_connections(&self.text("connections"))
    }

    /// Who hears what: the subscribers of states and the handlers of hooks. With
    /// [`Self::connections`], those that set states, that is all a plugin can have to do with a
    /// member.
    pub fn listeners(&self) -> Vec<ListenerInfo> {
        read_listeners(&self.text("listeners"))
    }

    /// Finds a member by its full ID, see [`resolve`].
    pub fn find(&self, full_id: &str) -> Option<MemberInfo> {
        resolve(full_id, &self.members(None)).cloned()
    }

    /// Follows reference edges starting at `(service, member)` to the root member.
    pub fn resolve_root(&self, service: &str, member: &str) -> Option<MemberInfo> {
        let all = self.members(None);
        let mut cur_svc = service.to_string();
        let mut cur_mem = member.to_string();
        for _ in 0..32 {
            let info = all.iter().find(|m| m.service == cur_svc && m.name == cur_mem)?.clone();
            match &info.ref_target {
                Some((next_svc, next_mem)) => {
                    cur_svc = next_svc.clone();
                    cur_mem = next_mem.clone();
                }
                None => return Some(info),
            }
        }
        None
    }
}

impl Ctx {
    /// Read-only view of the live bus graph (services, members, refs, connections, topology).
    pub fn graph(&self) -> Graph {
        Graph(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(service: &str, name: &str) -> MemberInfo {
        MemberInfo {
            service: service.into(),
            name: name.into(),
            kind: MemberKind::State,
            merge_mode: None,
            ref_target: None,
            transform: None,
            descriptor: Vec::new(),
        }
    }

    #[test]
    fn a_member_is_known_under_the_name_of_its_service_up_to_a_slash() {
        assert_eq!(known_as("mai2/io4"), "mai2");
        assert_eq!(known_as("io4"), "io4");
        assert_eq!(id_of("chusan/slider", "slider.1.up"), "chusan.slider.1.up");
        let members = [
            member("a", "b.c"),
            member("a.b", "c"),
            member("game", "version"),
            member("game/io4", "test"),
            member("game/slider", "slider.1.up"),
        ];
        let found = |id: &str| resolve(id, &members).map(|m| (m.service.as_str(), m.name.as_str()));
        // The longer name of a service counts.
        assert_eq!(found("a.b.c"), Some(("a.b", "c")));
        assert_eq!(found("game.version"), Some(("game", "version")));
        assert_eq!(found("game.test"), Some(("game/io4", "test")));
        assert_eq!(found("game.slider.1.up"), Some(("game/slider", "slider.1.up")));
        // What follows the `/` is no part of an ID.
        assert_eq!(found("game/io4.test"), None);
        assert_eq!(found("game.io4.test"), None);
    }
}
