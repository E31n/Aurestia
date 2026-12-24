# Disposable proof for the two limits missing from the public API. The pinned
# hashes guard every insertion point. Neither Cargo's registry nor the lock changes.
function New-SpikeCounters([string]$Sys, [string]$Scratch) {
    $copy = Join-Path $Scratch 'meter-sys'
    if (Test-Path -LiteralPath $copy) { throw 'Need a fresh scratch directory' }
    Copy-Item -LiteralPath $Sys -Destination $copy -Recurse
    $source = Join-Path $copy 'quickjs/quickjs.c'
    $header = Join-Path $copy 'quickjs/quickjs-opcode.h'
    if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne '4B34E47580807D436ECF848C68D5D1E332DE8E8FB14700B1B02A6DD296B2C248' -or
        (Get-FileHash -LiteralPath $header -Algorithm SHA256).Hash -ne '0054B0C45FD091AFA308C3FB93B5862E0B071235918D3D73E413D23FCE388BBC') {
        throw 'Expected the QuickJS sources bundled in rquickjs-sys 0.15.0'
    }
    $ops = [IO.File]::ReadAllLines($header)
    # The parser and the final short instructions use overlapping opcode
    # numbers. Append one to each list, preserving every existing number.
    $ops[299] = 'def(spk_tick, 1, 0, 0, none)'
    $ops[373] = 'DEF(spk_loop, 1, 0, 0, none)'
    [IO.File]::WriteAllLines($header, $ops)

    $c = [IO.File]::ReadAllLines($source)
    # Indices here are the original one-based line numbers AFTER which to insert.
    $c[345-1] += "`n    unsigned spk_active, spk_iterations, spk_depth, spk_reason;"
    $c[2547-1] += @'
void spk_begin(JSContext *ctx) {
    JSRuntime *rt = ctx->rt;
    rt->spk_active = 1;
    rt->spk_iterations = rt->spk_depth = rt->spk_reason = 0;
}
unsigned spk_end(JSContext *ctx) {
    ctx->rt->spk_active = 0;
    return ctx->rt->spk_reason;
}
'@
    # Count entry to the body, including the first pass through do/while.
    # for-in, for-of and for-await-of share the first parser site.
    foreach ($site in 29594,29862,29890,30071) {
        $c[$site-1] += "`n            emit_op(s, OP_spk_tick);"
    }
    $c[36324-1] += @'

        case OP_spk_tick:
            dbuf_putc(&bc_out, OP_spk_loop);
            break;
'@
    $c[21135-1] += @'
        CASE(OP_spk_loop):
            if (rt->spk_active && ++rt->spk_iterations > 200000) {
                rt->spk_reason = 1;
                JS_ThrowInterrupted(ctx);
                goto exception;
            }
            BREAK;
'@
    # Enter both ordinary and resumed JS frames. All return and exception
    # paths converge just before the previous frame is restored.
    foreach ($site in 18363,18434) {
        $c[$site-1] += @'

    if (rt->spk_active && ++rt->spk_depth > 256) {
        rt->spk_reason = 2;
        JS_ThrowInterrupted(ctx);
        goto exception;
    }
'@
    }
    $c[21234-1] += "`n    if (rt->spk_active) --rt->spk_depth;"
    # A larger frame can hit the byte guard first. Preserve this failure even
    # when user code catches the RangeError and returns an apparently good tree.
    $c[8817-1] += "`n    if (ctx->rt->spk_active) ctx->rt->spk_reason = 3;"
    [IO.File]::WriteAllLines($source, $c)

    $config = Join-Path $Scratch 'meter.toml'
    [IO.File]::WriteAllText($config, "paths = ['$($copy.Replace('\','/'))']")
    $config
}
