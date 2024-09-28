Thanks cranelift for making such a good method to output the IR 😀
Function printf (IR not available)

Function hey1 (IR not available)

Function hey2 (IR not available)

Function hey3 (IR not available)

Function test_2 IR:
function u0:0() system_v {
block0:
    return
}


Function hey_1 IR:
function u0:0() system_v {
block0:
    return
}


Function main IR:
function u0:0() -> i64 system_v {
    gv0 = symbol colocated userextname0
    gv1 = symbol colocated userextname2
    sig0 = () system_v
    sig1 = (i64) system_v
    fn0 = colocated u0:5 sig0
    fn1 = u0:0 sig1

block0:
    v0 = iconst.i64 23
    v1 = global_value.i64 gv0
    store v0, v1  ; v0 = 23
    call fn0()
    v2 = iconst.i64 0
    v3 = global_value.i64 gv1
    call fn1(v3)
    v4 = iconst.i64 0
    v5 = iconst.i64 0
    return v5  ; v5 = 0
}


