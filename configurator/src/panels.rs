use super::*;
pub fn show(ui:Ui,page:Page,width:f64){
 let e=ui.get();
 card(width,PANEL,move||{
 heading("Device",true);
 note(format!("{}    ·    {} keys    ·    {} LEDs",isycat::NAME,KEYS.len(),LEDS.len()),MUTED);
 toggle("N-key rollover",e.config.nkro,move|v|ui.with_mut(|s|s.edit(|c|c.nkro=v)));
 toggle("Dim LEDs on weak USB ports",e.config.power_limit,move|v|ui.with_mut(|s|s.edit(|c|c.power_limit=v)));
 toggle("Always power the extra USB-C port",e.config.extra_port,move|v|ui.with_mut(|s|s.edit(|c|c.extra_port=v)));
 });
}
