pub fn next_calls(n: usize, distinct: bool) -> String {
    let mut source = String::from(
        "BYTE ARRAY output(32)=$0600\nPROC Done=$07F0()\nBYTE FUNC Next<CONST BYTE Channel>()\n  OWN BYTE count=[0]\n  count==+1\nRETURN(count)\nPROC Main()\n",
    );
    for i in 0..n {
        let channel = if distinct { i + 1 } else { 1 };
        source.push_str(&format!("  output({i})=Next::<{channel}>()\n"));
    }
    source.push_str("  Done()\nRETURN\n");
    source
}
