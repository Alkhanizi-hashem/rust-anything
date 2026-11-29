var e = 1;
try { a(); } catch (e) { var e = 2; console.log(e); }
function h() { try { a(); } catch (e) { return e; } return e; }
try { a() } catch ({ message, name: n2 }) { message; }
try { a() } catch { }
