//@mutate let ex; nodes.forEach(x => {if(x instanceof A.AST_Import)ex=x;}); tree.body=tree.body.filter(s=>s!==ex); nodes.forEach(x => {if(x instanceof A.AST_Defun){x.body.push(ex);}});
import q from "x";
function f() { return 1; }
