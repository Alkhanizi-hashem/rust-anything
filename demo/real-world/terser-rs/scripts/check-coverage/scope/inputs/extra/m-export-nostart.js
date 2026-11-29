//@mutate let ex; nodes.forEach(x => {if(x instanceof A.AST_Export)ex=x;}); ex.start=null; tree.body=tree.body.filter(s=>s!==ex); nodes.forEach(x => {if(x instanceof A.AST_Defun){x.body.push(ex);}});
export var q = 1;
function f() { return 1; }
