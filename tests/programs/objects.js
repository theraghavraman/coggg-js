// Objects of WebAssembly, long enough that all of it is machine code. The
// module is this one, as hexadecimal numbers:
/*
(module
  (rec
    (type $shape (sub (struct (field $id i32) (field $next (mut (ref null $shape))))))
    (type $circle (sub $shape (struct (field $id i32) (field $next (mut (ref null $shape))) (field $r (mut f64)))))
    (type $ball (sub final $circle (struct (field $id i32) (field $next (mut (ref null $shape))) (field $r (mut f64)) (field $v (mut v128)) (field $b (mut i8)) (field $s (mut i16)) (field $f (mut f32)) (field $l (mut i64)))))
    (type $square (sub final $shape (struct (field $id i32) (field $next (mut (ref null $shape))) (field $a (mut f32))))))
  (type $bytes (array (mut i8)))
  (type $shorts (array (mut i16)))
  (type $ints (array (mut i32)))
  (type $longs (array (mut i64)))
  (type $singles (array (mut f32)))
  (type $doubles (array (mut f64)))
  (type $shapes (array (mut (ref null $shape))))
  (type $op (func (param i32 i32) (result i32)))
  (memory (export "m") 1)
  (elem declare func $add $mul $count)
  (func $add (type $op) (i32.add (local.get 0) (local.get 1)))
  (func $mul (type $op) (i32.mul (local.get 0) (i32.add (local.get 1) (i32.const 3))))
  (func $two (param i32) (result i32 i64) (i32.add (local.get 0) (i32.const 1)) (i64.extend_i32_s (local.get 0)))
  (func $make (param $i i32) (result (ref $shape))
    (if (i32.eqz (i32.rem_u (local.get $i) (i32.const 3)))
      (then (return (struct.new $square (local.get $i) (ref.null $shape) (f32.convert_i32_s (local.get $i))))))
    (if (i32.eq (i32.rem_u (local.get $i) (i32.const 3)) (i32.const 1))
      (then (return (struct.new $circle (local.get $i) (ref.null $shape) (f64.convert_i32_s (local.get $i))))))
    (struct.new $ball (local.get $i) (ref.null $shape) (f64.const 0.5) (i32x4.splat (local.get $i)) (local.get $i) (i32.mul (local.get $i) (i32.const 77)) (f32.const 1.5) (i64.const -7)))
  (func $size (param $s (ref null $shape)) (result f64)
    (block $none (result (ref null $shape))
      (block $c (result (ref $circle))
        (br_on_cast $c (ref null $shape) (ref $circle) (local.get $s))
        (br_if $none (ref.is_null (local.get $s)))
        (return (f64.promote_f32 (struct.get $square $a (ref.cast (ref $square)))))
      )
      (return (f64.mul (struct.get $circle $r) (f64.const 3))))
    drop (f64.const -1))
  (func $list (export "list") (param $n i32) (result f64)
    (local $i i32) (local $head (ref null $shape)) (local $s (ref null $shape)) (local $sum f64) (local $all (ref $shapes))
    (local.set $all (array.new_default $shapes (i32.const 100)))
    (loop $l
      (local.set $s (call $make (local.get $i)))
      (struct.set $shape $next (ref.as_non_null (local.get $s)) (local.get $head))
      (local.set $head (local.get $s))
      ;; Old ones get to know new ones.
      (if (i32.eqz (i32.rem_u (local.get $i) (i32.const 50)))
        (then
          (array.set $shapes (local.get $all) (i32.rem_u (local.get $i) (i32.const 100)) (local.get $s))
          (local.set $head (ref.null $shape))))
      (drop (struct.new_default $ball))
      (if (ref.test (ref $ball) (local.get $s))
        (then
          (struct.set $ball $l (ref.cast (ref $ball) (local.get $s)) (i64.extend_i32_s (local.get $i)))
          (struct.set $ball $b (ref.cast (ref $ball) (local.get $s)) (i32.const 0x1ff))
          (struct.set $ball $v (ref.cast (ref $ball) (local.get $s)) (i32x4.add (struct.get $ball $v (ref.cast (ref $ball) (local.get $s))) (i32x4.splat (i32.const 9))))
          (local.set $sum (f64.add (local.get $sum) (f64.convert_i32_s
            (i32.add (i32.add (struct.get_s $ball $b (ref.cast (ref $ball) (local.get $s))) (struct.get_s $ball $s (ref.cast (ref $ball) (local.get $s))))
              (i32.add (i32x4.extract_lane 2 (struct.get $ball $v (ref.cast (ref $ball) (local.get $s)))) (i32.wrap_i64 (struct.get $ball $l (ref.cast (ref $ball) (local.get $s)))))))))))
      (local.set $sum (f64.add (local.get $sum) (call $size (local.get $s))))
      (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (local.get $n))))
    (local.set $s (array.get $shapes (local.get $all) (i32.const 50)))
    (loop $m
      (if (i32.eqz (ref.is_null (local.get $s)))
        (then
          (local.set $sum (f64.add (local.get $sum) (f64.convert_i32_s (struct.get $shape $id (local.get $s)))))
          (local.set $s (struct.get $shape $next (local.get $s)))
          (br $m))))
    (f64.add (local.get $sum) (call $size (ref.null $shape))))
  (func $arrays (export "arrays") (param $n i32) (result f64)
    (local $i i32) (local $k i32) (local $sum f64) (local $b (ref $bytes)) (local $s (ref $shorts)) (local $w (ref $ints)) (local $l (ref $longs)) (local $f (ref $singles)) (local $d (ref $doubles))
    (local.set $b (array.new $bytes (i32.const -3) (i32.const 33)))
    (local.set $s (array.new_default $shorts (i32.const 33)))
    (local.set $w (array.new_fixed $ints 3 (i32.const 5) (i32.const 6) (i32.const 7)))
    (local.set $l (array.new_default $longs (i32.const 33)))
    (local.set $f (array.new $singles (f32.const 0.25) (i32.const 33)))
    (local.set $d (array.new_default $doubles (i32.const 33)))
    (loop $o
      (local.set $k (i32.rem_u (local.get $i) (i32.const 33)))
      (array.set $bytes (local.get $b) (local.get $k) (i32.add (array.get_s $bytes (local.get $b) (local.get $k)) (local.get $i)))
      (array.set $shorts (local.get $s) (local.get $k) (i32.add (array.get_u $bytes (local.get $b) (local.get $k)) (i32.mul (local.get $i) (i32.const 1001))))
      (array.set $ints (local.get $w) (i32.rem_u (local.get $i) (array.len (local.get $w))) (i32.add (array.get_s $shorts (local.get $s) (local.get $k)) (array.get $ints (local.get $w) (i32.const 1))))
      (array.set $longs (local.get $l) (local.get $k) (i64.sub (array.get $longs (local.get $l) (local.get $k)) (i64.extend_i32_s (array.get $ints (local.get $w) (i32.const 0)))))
      (array.set $singles (local.get $f) (local.get $k) (f32.add (array.get $singles (local.get $f) (local.get $k)) (f32.const 1.5)))
      (array.set $doubles (local.get $d) (local.get $k) (f64.add (f64.promote_f32 (array.get $singles (local.get $f) (local.get $k))) (f64.convert_i64_s (array.get $longs (local.get $l) (local.get $k)))))
      (local.set $sum (f64.add (f64.mul (local.get $sum) (f64.const 0.5)) (array.get $doubles (local.get $d) (local.get $k))))
      (if (i32.eqz (local.get $k))
        (then
          (array.copy $longs $longs (local.get $l) (i32.const 3) (local.get $l) (i32.const 0) (i32.const 20))
          (array.fill $bytes (local.get $b) (i32.const 4) (local.get $i) (i32.const 9))
          (memory.fill (i32.const 100) (local.get $i) (i32.const 40))
          (memory.copy (i32.const 120) (i32.const 110) (i32.const 50))
          (local.set $sum (f64.add (local.get $sum) (f64.convert_i32_u (i32.load (i32.const 158)))))))
      (br_if $o (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (local.get $n))))
    (local.get $sum))
  (func $count (param $n i32) (param $sum i32) (result i32)
    (if (i32.eqz (local.get $n)) (then (return (local.get $sum))))
    (return_call $count (i32.sub (local.get $n) (i32.const 1)) (i32.xor (i32.add (local.get $sum) (local.get $n)) (i32.shl (local.get $sum) (i32.const 1)))))
  (func $calls (export "calls") (param $n i32) (result i32)
    (local $i i32) (local $sum i32) (local $f (ref $op)) (local $l i64) (local $any anyref)
    (local.set $f (ref.func $add))
    (loop $o
      (local.set $f (if (result (ref $op)) (i32.and (local.get $i) (i32.const 4)) (then (ref.func $add)) (else (ref.func $mul))))
      (local.set $sum (call_ref $op (local.get $sum) (local.get $i) (local.get $f)))
      (call $two (local.get $sum))
      (local.set $l)
      (local.set $sum (i32.xor (i32.wrap_i64 (local.get $l))))
      (local.set $any (if (result anyref) (i32.and (local.get $i) (i32.const 1)) (then (ref.i31 (local.get $sum))) (else (array.new_default $ints (i32.const 2)))))
      (if (ref.test (ref i31) (local.get $any))
        (then (local.set $sum (i32.add (local.get $sum) (i32.sub (i31.get_s (ref.cast (ref i31) (local.get $any))) (i31.get_u (ref.cast (ref i31) (local.get $any)))))))
        (else (local.set $sum (i32.add (local.get $sum) (ref.test (ref $ints) (local.get $any))))))
      (local.set $sum (i32.add (local.get $sum) (ref.test (ref $bytes) (local.get $any))))
      (local.set $sum (call $count (i32.and (local.get $i) (i32.const 15)) (local.get $sum)))
      (br_if $o (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (local.get $n))))
    (local.get $sum))
  ;; What goes wrong, after it went well for long.
  (func (export "wrong") (param $n i32) (param $how i32) (result i32)
    (local $i i32) (local $a (ref null $ints)) (local $s (ref null $shape)) (local $sum i32)
    (local.set $a (array.new_default $ints (i32.const 4)))
    (local.set $s (call $make (i32.const 1)))
    (loop $o
      (if (i32.eq (local.get $i) (local.get $n))
        (then
          (if (i32.eq (local.get $how) (i32.const 0)) (then (local.set $a (ref.null $ints))))
          (if (i32.eq (local.get $how) (i32.const 1)) (then (local.set $a (array.new_default $ints (i32.const 1)))))
          (if (i32.eq (local.get $how) (i32.const 2)) (then (local.set $s (ref.null $shape))))
          (if (i32.eq (local.get $how) (i32.const 3)) (then (local.set $s (call $make (i32.const 3)))))))
      (array.set $ints (local.get $a) (i32.and (local.get $i) (i32.const 3)) (local.get $i))
      (local.set $sum (i32.add (local.get $sum) (array.get $ints (local.get $a) (i32.const 1))))
      (local.set $sum (i32.add (local.get $sum) (struct.get $shape $id (local.get $s))))
      (drop (ref.cast (ref $circle) (local.get $s)))
      (br_if $o (i32.le_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (local.get $n))))
    (local.get $sum)))
*/
const text = `
0061736d0100000001720e4e0450005f027f006300015001005f037f006300017c014f01015f087f006300017c017b017801
77017d017e014f01005f037f006300017d015e78015e77015e7f015e7e015e7d015e7c015e63000160027f7f017f60017f02
7f7e60017f01640060016300017c60017f017c60017f017f030b0a0b0b0c0d0e0f0f0b100b0503010001072505016d020004
6c69737400050661727261797300060563616c6c7300080577726f6e6700090907010300030001070aad080a070020002001
6a0b0a002000200141036a6c0b0a00200041016a2000ac0b4f0020004103704504402000d0002000b2fb00030f0b20004103
7041014604402000d0002000b7fb00010f0b2000d00044000000000000e03f2000fd112000200041cd006c430000c03f4279
fb00020b39000263000264012000fb18010000012000d10d01fb1603fb020302bb0f0bfb020102440000000000000840a20f
0b1a44000000000000f0bf0bf70104017f026300017c01640a41e400fb070a210503402001100321032003d42002fb050001
2003210220014132704504402005200141e400702003fb0e0ad00021020bfb01021a2003fb140204402003fb16022001acfb
0502072003fb160241ff03fb0502042003fb16022003fb1602fb0202034109fd11fdae01fb05020320042003fb1602fb0302
042003fb1602fb0302056a2003fb1602fb020203fd1b022003fb1602fb020207a76a6ab7a021040b200420031004a0210420
0141016a22012000490d000b20054132fb0b0a210303402003d145044020042003fb020000b7a021042003fb02000121030c
010b0b2004d0001004a00bc10208027f017c016404016405016406016407016408016409417d4121fb060421044121fb0705
2105410541064107fb08060321064121fb07072107430000803e4121fb060821084121fb0709210903402001412170210220
04200220042002fb0c0420016afb0e042005200220042002fb0d04200141e9076c6afb0e05200620012006fb0f7020052002
fb0c0520064101fb0b066afb0e062007200220072002fb0b0720064100fb0b06ac7dfb0e072008200220082002fb0b084300
00c03f92fb0e082009200220082002fb0b08bb20072002fb0b07b9a0fb0e09200344000000000000e03fa220092002fb0b09
a02103200245044020074103200741004114fb1107072004410420014109fb100441e40020014128fc0b0041f80041ee0041
32fc0a00002003419e01280200b8a021030b200141016a22012000490d000b20030b1d00200045044020010f0b200041016b
200120006a20014101747312070b960104027f01640b017e016ed20021030340200141047104640bd20005d2010b21032002
20012003140b21022002100221042004a77321022001410171046e2002fb1c054102fb07060b21052005fb146c0440200220
05fb166cfb1d2005fb166cfb1e6b6a21020520022005fb14066a21020b20022005fb14046a21022001410f71200210072102
200141016a22012000490d000b20020b900104017f016306016300017f4104fb070621034101100321040340200220004604
4020014100460440d00621030b200141014604404101fb070621030b20014102460440d00021040b20014103460440410310
0321040b0b200320024103712002fb0e06200520034101fb0b066a210520052004fb0200006a21052004fb16011a20024101
6a220220004d0d000b20050b008e03046e616d65013809000361646401036d756c020374776f03046d616b65040473697a65
05046c69737406066172726179730705636f756e74080563616c6c730282010703010001690401000173050600016e010169
020468656164030173040373756d0503616c6c060a00016e01016902016b030373756d04016205017306017707016c080166
090164070200016e010373756d080600016e010169020373756d03016604016c0503616e79090600016e0103686f77020169
030161040173050373756d032305040200046e6f6e65010163050200016c03016d060100016f080100016f090100016f0458
0c000573686170650106636972636c65020462616c6c030673717561726504056279746573050673686f7274730604696e74
7307056c6f6e6773080773696e676c65730907646f75626c65730a067368617065730b026f700a490400020002696401046e
65787401030002696401046e65787402017202080002696401046e65787402017203017604016205017306016607016c0303
0002696401046e657874020161`;
const bytes = Uint8Array.from(text.match(/\w\w/g), (c) => parseInt(c, 16));
const { list, arrays, calls, wrong } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
console.log(list(10), list(1000), list(100000));
console.log(arrays(40), arrays(1000), arrays(100000));
console.log(calls(3), calls(1000), calls(100000));
for (let how = 0; how < 5; how++) {
  try {
    console.log(wrong(5000, how));
  } catch (e) {
    console.log(how, e instanceof WebAssembly.RuntimeError);
  }
}
