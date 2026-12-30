//! sins has the functions that plugins call, each as it is listed, and makes the table of a
//! plugin of them (`sins_plugin::interface::table`), as a loader can that runs plugin DLLs made
//! for a sins before this one. These are the tests of that with the functions of sins itself.

use sins_plugin::abi::Api;
use sins_plugin::functions::FUNCTIONS;
use sins_plugin::interface::table;

mod tests {
    use super::*;

    fn listed() -> Vec<(String, u64)> {
        FUNCTIONS.iter().map(|(name, signature)| (name.to_string(), *signature)).collect()
    }

    #[test]
    fn a_plugin_gets_its_functions_in_the_order_it_lists_them() {
        crate::host::bind();
        let api = crate::host::api();
        let all = listed();
        // As sins has them itself.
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
    /// `sins-plugin/samples/functions.txt` has all: sins goes on having each as it was.
    #[test]
    fn what_plugins_were_built_with_is_still_there() {
        crate::host::bind();
        let text = include_str!("../../sins-plugin/samples/functions.txt");
        let functions = text.lines().filter(|line| !line.starts_with('#') && !line.is_empty());
        let mut seen = 0;
        for line in functions {
            let (name, number) = line.split_once(" 0x").expect(line);
            let function = (name.to_string(), u64::from_str_radix(number, 16).expect(line));
            if let Err(why) = table(&[function]) {
                panic!(
                    "{line}: {why}\nPlugins that are built use this function: have it as it \
                     was, or take its line out of sins-plugin/samples/functions.txt, which says \
                     that such plugins are left out from now on"
                );
            }
            seen += 1;
        }
        assert!(seen >= FUNCTIONS.len());
    }

    #[test]
    fn a_function_that_is_not_there_is_named() {
        crate::host::bind();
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
