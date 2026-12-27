//! The functions that plugins call, by name. A plugin lists the ones it uses, each with what it
//! takes it to be, and gets a table of them in the order of its list, see
//! `srs_plugin::interface`.

use std::collections::HashMap;
use std::sync::LazyLock;

use srs_plugin::abi::Api;
use srs_plugin::functions::FUNCTIONS;

/// The functions of srs: where each is, by its name and what it is.
fn own() -> &'static HashMap<(&'static str, u64), usize> {
    static OWN: LazyLock<HashMap<(&'static str, u64), usize>> = LazyLock::new(|| {
        // Its own table is in the order of its own list, and has nothing but functions.
        let table = (crate::host::api() as *const Api).cast::<usize>();
        let at = |n: usize| unsafe { table.add(n).read() };
        FUNCTIONS
            .iter()
            .enumerate()
            .map(|(n, (name, signature))| ((*name, *signature), at(n)))
            .collect()
    });
    &OWN
}

/// The functions in `list`, in that order: the table of a plugin that lists them. `Err` says
/// which function is missing, for the user.
pub fn table(list: &[(String, u64)]) -> Result<Vec<usize>, String> {
    let function = |(name, signature): &(String, u64)| {
        own().get(&(name.as_str(), *signature)).copied().ok_or_else(|| {
            match own().keys().any(|(known, _)| known == name) {
                true => format!(
                    "it uses the function '{name}' of srs as it is in another version of srs \
                     than this one: update it, and srs"
                ),
                false => format!(
                    "it uses the function '{name}' of srs, which this srs does not have: \
                     update it, and srs"
                ),
            }
        })
    };
    list.iter().map(function).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed() -> Vec<(String, u64)> {
        FUNCTIONS.iter().map(|(name, signature)| (name.to_string(), *signature)).collect()
    }

    #[test]
    fn a_plugin_gets_its_functions_in_the_order_it_lists_them() {
        let api = crate::host::api();
        let all = listed();
        // As srs has them itself.
        let own = table(&all).unwrap();
        assert_eq!(own.len() * size_of::<usize>(), size_of::<Api>());
        let own = unsafe { &*own.as_ptr().cast::<Api>() };
        assert_eq!(own.log as usize, api.log as usize);
        assert_eq!(own.unused_settings as usize, api.unused_settings as usize);

        // In another order, and only some: each is where the plugin has it.
        let some: Vec<(String, u64)> = ["state_set", "log", "graph"]
            .iter()
            .map(|name| all.iter().find(|f| f.0 == *name).unwrap().clone())
            .collect();
        let want = [api.state_set as usize, api.log as usize, api.graph as usize];
        assert_eq!(table(&some).unwrap(), want);
    }

    /// A plugin built before lists the functions of its day, which
    /// `srs-plugin/samples/functions.txt` has all: srs goes on having each as it was.
    #[test]
    fn what_plugins_were_built_with_is_still_there() {
        let text = include_str!("../../srs-plugin/samples/functions.txt");
        let functions = text.lines().filter(|line| !line.starts_with('#') && !line.is_empty());
        let mut seen = 0;
        for line in functions {
            let (name, number) = line.split_once(" 0x").expect(line);
            let function = (name.to_string(), u64::from_str_radix(number, 16).expect(line));
            if let Err(why) = table(&[function]) {
                panic!(
                    "{line}: {why}\nPlugins that are built use this function: have it as it \
                     was, or take its line out of srs-plugin/samples/functions.txt, which says \
                     that such plugins are left out from now on"
                );
            }
            seen += 1;
        }
        assert!(seen >= FUNCTIONS.len());
    }

    #[test]
    fn a_function_that_is_not_there_is_named() {
        let mut list = listed();
        list.push(("fly".into(), 7));
        let why = table(&list).unwrap_err();
        assert!(why.contains("'fly'") && why.contains("does not have"), "{why}");
        // One that is there, as it was at another time.
        list.pop();
        list[0].1 ^= 1;
        let why = table(&list).unwrap_err();
        assert!(why.contains("'log'") && why.contains("another version"), "{why}");
    }
}
