#include "manual.h"
const manual_node *manual_at(const manual_document *d,uint64_t n) {return &((const manual_node*)d->nodes.data)[n];}
static manual_node *mut(manual_document *d,uint64_t n) {return &((manual_node*)d->nodes.data)[n];}
void manual_clear(manual_document *d) {user_free(&d->nodes);*d=(manual_document){0};}
static void spaces(manual_document *d) {while(d->at<d->end&&(*d->at==' '||*d->at=='\n'||*d->at=='\t'||*d->at=='\r'))d->at++;}
static bool take(manual_document *d,unsigned c) {spaces(d);if(d->at==d->end||*d->at!=c)return false;d->at++;return true;}
static unsigned hex(unsigned c) {if(c>='0'&&c<='9')return c-'0';if(c>='a'&&c<='f')return c-'a'+10;if(c>='A'&&c<='F')return c-'A'+10;return 16;}
static bool hex4(manual_document *d,uint32_t *v) {
    *v=0;if(d->end-d->at<4)return false;
    for(unsigned i=0;i<4;i++){unsigned h=hex(*d->at++);if(h==16)return false;*v=*v*16+h;}return true;
}
static unsigned char *encode(unsigned char *out,uint32_t v) {
    if(v<0x80)*out++=v;
    else if(v<0x800){*out++=0xc0|(v>>6);*out++=0x80|(v&63);}
    else if(v<0x10000){*out++=0xe0|(v>>12);*out++=0x80|((v>>6)&63);*out++=0x80|(v&63);}
    else {*out++=0xf0|(v>>18);*out++=0x80|((v>>12)&63);*out++=0x80|((v>>6)&63);*out++=0x80|(v&63);}return out;
}
static char *string(manual_document *d) {
    if(!take(d,'"'))return 0;
    unsigned char *start=d->at,*out=start;
    while(d->at<d->end) {
        unsigned c=*d->at++;uint32_t v=c;
        if(c=='"'){*out=0;return (char*)start;}
        if(c=='\\') {
            if(d->at==d->end)return 0;c=*d->at++;
            if(c=='u') {
                if(!hex4(d,&v))return 0;
                if(v>=0xd800&&v<=0xdbff) {
                    if(d->end-d->at<2||d->at[0]!='\\'||d->at[1]!='u')return 0;d->at+=2;
                    uint32_t low;if(!hex4(d,&low)||low<0xdc00||low>0xdfff)return 0;
                    v=0x10000+((v-0xd800)<<10)+(low-0xdc00);
                }else if(v>=0xdc00&&v<=0xdfff)return 0;
            }else if(c=='"'||c=='\\'||c=='/')v=c;
            else if(c=='b')v=8;else if(c=='f')v=12;else if(c=='n')v=10;else if(c=='r')v=13;else if(c=='t')v=9;else return 0;
        }else if(c<32)return 0;
        else if(c>=128) {
            unsigned count;uint32_t min;
            if(c>=0xc2&&c<=0xdf){count=1;v=c&31;min=0x80;}
            else if(c>=0xe0&&c<=0xef){count=2;v=c&15;min=0x800;}
            else if(c>=0xf0&&c<=0xf4){count=3;v=c&7;min=0x10000;}else return 0;
            if((uint64_t)(d->end-d->at)<count)return 0;
            while(count--){unsigned x=*d->at++;if((x&0xc0)!=0x80)return 0;v=(v<<6)|(x&63);}
            if(v<min||v>0x10ffff||(v>=0xd800&&v<=0xdfff))return 0;
        }
        if(!v)return 0;out=encode(out,v);
    }
    return 0;
}
static uint64_t node(manual_document *d,unsigned depth,char *key) {
    spaces(d);if(d->at==d->end)return 0;
    manual_node n={.key=key};unsigned c=*d->at;
    if(c=='{'||c=='[')n.type=c=='{'?M_OBJECT:M_ARRAY;
    else if(c=='"'){n.type=M_STRING;n.text=string(d);if(!n.text)return 0;}
    else if(c>='0'&&c<='9') {
        n.type=M_NUMBER;bool zero=c=='0';d->at++;n.number=c-'0';
        while(d->at<d->end&&*d->at>='0'&&*d->at<='9') {
            unsigned digit=*d->at++-'0';if(zero||n.number>(UINT64_MAX-digit)/10)return 0;n.number=n.number*10+digit;
        }
    }else {
        const char *literal=c=='t'?"true":c=='f'?"false":c=='n'?"null":"";
        if(!*literal)return 0;
        for(const char *p=literal;*p;p++)if(d->at==d->end||*d->at++!=*p)return 0;
        n.type=c=='n'?M_NULL:M_BOOL;n.number=c=='t';
    }
    if((n.type==M_OBJECT||n.type==M_ARRAY)&&depth==64)return 0;
    uint64_t index=d->nodes.length/sizeof n;
    if(!user_append(&d->nodes,&n,sizeof n)){d->exhausted=true;return 0;}
    if(n.type==M_OBJECT||n.type==M_ARRAY) {
        d->at++;unsigned close=n.type==M_OBJECT?'}':']';uint64_t previous=0;
        if(take(d,close))return index;
        for(;;) {
            char *child_key=0;
            if(n.type==M_OBJECT) {
                child_key=string(d);if(!child_key||!take(d,':'))return 0;
                for(uint64_t x=manual_at(d,index)->first;x;x=manual_at(d,x)->next)if(user_equal(manual_at(d,x)->key,child_key))return 0;
            }
            uint64_t child=node(d,depth+1,child_key);if(!child)return 0;
            if(previous)mut(d,previous)->next=child;else mut(d,index)->first=child;previous=child;
            if(take(d,close))break;
            if(!take(d,','))return 0;
        }
    }
    return index;
}
bool manual_parse(manual_document *d,unsigned char *input,uint64_t length) {
    d->at=input;d->end=input+length;
    manual_node empty={0};if(!user_append(&d->nodes,&empty,sizeof empty)){d->exhausted=true;return false;}
    if(node(d,0,0)!=1){d->error="invalid JSON";return false;}spaces(d);
    if(d->at!=d->end){d->error="trailing JSON bytes";return false;}return true;
}
uint64_t manual_field(const manual_document *d,uint64_t n,const char *key) {
    if(manual_at(d,n)->type!=M_OBJECT)return 0;
    for(uint64_t x=manual_at(d,n)->first;x;x=manual_at(d,x)->next)if(user_equal(manual_at(d,x)->key,key))return x;
    return 0;
}
uint64_t manual_count(const manual_document *d,uint64_t n) {uint64_t count=0;for(uint64_t x=manual_at(d,n)->first;x;x=manual_at(d,x)->next)count++;return count;}
bool manual_identity(const char *s) {
    if(!s||!((*s>='A'&&*s<='Z')||(*s>='a'&&*s<='z')||(*s>='0'&&*s<='9')))return false;
    for(;*s;s++)if(!((*s>='A'&&*s<='Z')||(*s>='a'&&*s<='z')||(*s>='0'&&*s<='9')||*s=='_'||*s=='.'||*s=='+'||*s=='-'))return false;
    return true;
}
static bool fields(const manual_document *d,uint64_t n,const char *const *required,unsigned nr,const char *const *optional,unsigned no) {
    if(manual_at(d,n)->type!=M_OBJECT)return false;
    for(unsigned i=0;i<nr;i++)if(!manual_field(d,n,required[i]))return false;
    for(uint64_t x=manual_at(d,n)->first;x;x=manual_at(d,x)->next) {
        bool known=false;for(unsigned i=0;i<nr;i++)known|=user_equal(manual_at(d,x)->key,required[i]);
        for(unsigned i=0;i<no;i++)known|=user_equal(manual_at(d,x)->key,optional[i]);if(!known)return false;
    }return true;
}
static bool field_type(const manual_document *d,uint64_t n,const char *key,unsigned type) {return manual_at(d,manual_field(d,n,key))->type==type;}
static const char *text_field(const manual_document *d,uint64_t n,const char *key) {const manual_node *v=manual_at(d,manual_field(d,n,key));return v->type==M_STRING?v->text:"";}
static bool choice(const char *s,const char *a,const char *b,const char *c) {return user_equal(s,a)||user_equal(s,b)||(c&&user_equal(s,c));}
static bool value_type(const manual_document *d,uint64_t n,const char *kind) {return manual_at(d,n)->type==(user_equal(kind,"u64")?M_NUMBER:user_equal(kind,"flag")?M_BOOL:M_STRING);}
static uint64_t option_id(const manual_document *d,uint64_t options,const char *id) {
    for(uint64_t x=manual_at(d,options)->first;x;x=manual_at(d,x)->next)if(user_equal(text_field(d,x,"id"),id))return x;return 0;
}
static bool references(const manual_document *d,uint64_t refs,uint64_t opts,const char *self) {
    if(manual_at(d,refs)->type!=M_ARRAY)return false;
    for(uint64_t x=manual_at(d,refs)->first;x;x=manual_at(d,x)->next) {
        const manual_node *v=manual_at(d,x);if(v->type!=M_STRING||!option_id(d,opts,v->text)||(self&&user_equal(self,v->text)))return false;
        for(uint64_t y=manual_at(d,refs)->first;y!=x;y=manual_at(d,y)->next)if(user_equal(v->text,manual_at(d,y)->text))return false;
    }return true;
}
static bool interface(manual_document *d,uint64_t n,unsigned depth,bool top) {
    if(depth>16)return false;
    const char *req[]={"id","summary","parser","arguments","options","constraints","subcommands","prose","kind","aliases"};
    const char *optional[]={"policy"};
    if(!fields(d,n,req,top?10:8,optional,1)||!manual_identity(text_field(d,n,"id"))||!field_type(d,n,"summary",M_STRING))return false;
    const char *parser=text_field(d,n,"parser");if(!choice(parser,"generated","documentation-only",0))return false;
    uint64_t policy=manual_field(d,n,"policy");
    if(user_equal(parser,"generated")||policy) {
        const char *keys[]={"option_mode","double_dash","unknown_option","short_clusters"};
        if(!fields(d,policy,keys,4,0,0)||!choice(text_field(d,policy,"option_mode"),"leading","intermixed","literal")||!choice(text_field(d,policy,"double_dash"),"terminator","operand",0)||!choice(text_field(d,policy,"unknown_option"),"error","operand",0)||!field_type(d,policy,"short_clusters",M_BOOL))return false;
    }
    for(unsigned i=3;i<(top?10:8);i++)if(i!=8&&!field_type(d,n,req[i],M_ARRAY))return false;
    if(top) {
        if(!choice(text_field(d,n,"kind"),"program","dispatcher","applet"))return false;
        for(uint64_t x=manual_at(d,manual_field(d,n,"aliases"))->first;x;x=manual_at(d,x)->next)if(manual_at(d,x)->type!=M_STRING||!manual_identity(manual_at(d,x)->text))return false;
    }
    uint64_t args=manual_field(d,n,"arguments");
    for(uint64_t x=manual_at(d,args)->first;x;x=manual_at(d,x)->next) {
        const char *keys[]={"id","metavar","summary","type","min","max"},*opt[]={"default"};
        const char *kind=text_field(d,x,"type");uint64_t min=manual_field(d,x,"min"),max=manual_field(d,x,"max"),def=manual_field(d,x,"default");
        if(!fields(d,x,keys,6,opt,1)||!manual_identity(text_field(d,x,"id"))||!field_type(d,x,"metavar",M_STRING)||!field_type(d,x,"summary",M_STRING)||!choice(kind,"string","u64",0)||manual_at(d,min)->type!=M_NUMBER||(manual_at(d,max)->type!=M_NUMBER&&manual_at(d,max)->type!=M_NULL))return false;
        if(manual_at(d,max)->type==M_NUMBER&&manual_at(d,max)->number<manual_at(d,min)->number)return false;
        if(manual_at(d,x)->next&&(manual_at(d,min)->number!=1||manual_at(d,max)->type!=M_NUMBER||manual_at(d,max)->number!=1))return false;
        if(def&&(!value_type(d,def,kind)||manual_at(d,min)->number||manual_at(d,max)->type!=M_NUMBER||manual_at(d,max)->number!=1))return false;
        for(uint64_t y=manual_at(d,args)->first;y!=x;y=manual_at(d,y)->next)if(user_equal(text_field(d,y,"id"),text_field(d,x,"id")))return false;
    }
    uint64_t opts=manual_field(d,n,"options");
    for(uint64_t x=manual_at(d,opts)->first;x;x=manual_at(d,x)->next) {
        const char *keys[]={"id","summary","type"},*opt[]={"short","long","metavar","default","repeatable"};
        const char *kind=text_field(d,x,"type");uint64_t def=manual_field(d,x,"default");
        if(!fields(d,x,keys,3,opt,5)||!manual_identity(text_field(d,x,"id"))||!field_type(d,x,"summary",M_STRING)||!choice(kind,"flag","string","u64")||(manual_field(d,x,"repeatable")&&!field_type(d,x,"repeatable",M_BOOL))||(def&&!value_type(d,def,kind)))return false;
        const char *sh=text_field(d,x,"short"),*lo=text_field(d,x,"long");
        if(!*sh&&!*lo)return false;
        if(manual_field(d,x,"short")&&(!manual_identity(sh)||sh[1]||(unsigned char)*sh>=128))return false;
        if(manual_field(d,x,"long")&&!manual_identity(lo))return false;
        if(manual_field(d,x,"metavar")&&!field_type(d,x,"metavar",M_STRING))return false;
        for(uint64_t y=manual_at(d,opts)->first;y!=x;y=manual_at(d,y)->next) {
            if(user_equal(text_field(d,x,"id"),text_field(d,y,"id"))||(*sh&&user_equal(sh,text_field(d,y,"short")))||(*lo&&user_equal(lo,text_field(d,y,"long"))))return false;
        }
    }
    uint64_t cons=manual_field(d,n,"constraints");
    for(uint64_t x=manual_at(d,cons)->first;x;x=manual_at(d,x)->next) {
        uint64_t exclusive=manual_field(d,x,"exclusive"),requires=manual_field(d,x,"requires");
        if(manual_at(d,x)->type!=M_OBJECT||manual_count(d,x)!=1||(!exclusive&&!requires))return false;
        if(exclusive) {if(!references(d,exclusive,opts,0)||manual_count(d,exclusive)<2)return false;}
        else {
            const char *keys[]={"option","all"};const char *self=text_field(d,requires,"option");uint64_t all=manual_field(d,requires,"all");
            if(!fields(d,requires,keys,2,0,0)||!option_id(d,opts,self)||!references(d,all,opts,self)||!manual_count(d,all))return false;
        }
    }
    // Check dependency transitive closure per option, without a population cap.
    user_buffer closure={0};uint64_t population=d->nodes.length/sizeof(manual_node);
    if(manual_count(d,cons)) {
        if(!user_grow(&closure,population)){d->exhausted=true;return false;}
        for(uint64_t start=manual_at(d,opts)->first;start;start=manual_at(d,start)->next) {
            for(uint64_t i=0;i<population;i++)closure.data[i]=0;closure.data[start]=1;bool changed;
            do {
                changed=false;
                for(uint64_t x=manual_at(d,cons)->first;x;x=manual_at(d,x)->next) {
                    uint64_t r=manual_field(d,x,"requires");if(!r)continue;
                    if(!closure.data[option_id(d,opts,text_field(d,r,"option"))])continue;
                    for(uint64_t y=manual_at(d,manual_field(d,r,"all"))->first;y;y=manual_at(d,y)->next) {
                        uint64_t z=option_id(d,opts,manual_at(d,y)->text);if(!closure.data[z]){closure.data[z]=1;changed=true;}
                    }
                }
            }while(changed);
            for(uint64_t x=manual_at(d,cons)->first;x;x=manual_at(d,x)->next) {
                uint64_t e=manual_field(d,x,"exclusive"),present=0;
                for(uint64_t y=manual_at(d,e)->first;y;y=manual_at(d,y)->next)present+=closure.data[option_id(d,opts,manual_at(d,y)->text)]!=0;
                if(present>1){user_free(&closure);return false;}
            }
        }
        user_free(&closure);
    }
    uint64_t children=manual_field(d,n,"subcommands");
    for(uint64_t x=manual_at(d,children)->first;x;x=manual_at(d,x)->next) {
        if(!interface(d,x,depth+1,false))return false;
        for(uint64_t y=manual_at(d,children)->first;y!=x;y=manual_at(d,y)->next)if(user_equal(text_field(d,y,"id"),text_field(d,x,"id")))return false;
    }
    for(uint64_t x=manual_at(d,manual_field(d,n,"prose"))->first;x;x=manual_at(d,x)->next) {
        const char *keys[]={"heading","markdown"};if(!fields(d,x,keys,2,0,0)||!field_type(d,x,"heading",M_STRING)||!field_type(d,x,"markdown",M_STRING))return false;
    }
    return true;
}
static bool matches(const manual_document *d,uint64_t n,const char *name) {
    if(user_equal(text_field(d,n,"id"),name))return true;
    for(uint64_t x=manual_at(d,manual_field(d,n,"aliases"))->first;x;x=manual_at(d,x)->next)if(user_equal(manual_at(d,x)->text,name))return true;return false;
}
bool manual_validate(manual_document *d) {
    const char *keys[]={"version","default","commands"};
    if(!fields(d,1,keys,3,0,0)||!field_type(d,1,"version",M_NUMBER)||manual_at(d,manual_field(d,1,"version"))->number!=1||!manual_identity(text_field(d,1,"default"))||!field_type(d,1,"commands",M_ARRAY))goto bad;
    uint64_t commands=manual_field(d,1,"commands"),programs=0,dispatchers=0,applets=0,def=0;
    for(uint64_t x=manual_at(d,commands)->first;x;x=manual_at(d,x)->next) {
        if(!interface(d,x,1,true))goto bad;
        const char *kind=text_field(d,x,"kind");programs+=user_equal(kind,"program");dispatchers+=user_equal(kind,"dispatcher");applets+=user_equal(kind,"applet");
        if(user_equal(text_field(d,x,"id"),text_field(d,1,"default")))def=x;
        if(matches(d,x,text_field(d,x,"id"))) {
            // IDs and aliases are globally unique, including within one entry.
            uint64_t aliases=manual_field(d,x,"aliases");
            for(uint64_t a=manual_at(d,aliases)->first;a;a=manual_at(d,a)->next) {
                const char *name=manual_at(d,a)->text;if(user_equal(name,text_field(d,x,"id")))goto bad;
                for(uint64_t b=manual_at(d,aliases)->first;b!=a;b=manual_at(d,b)->next)if(user_equal(name,manual_at(d,b)->text))goto bad;
            }
            for(uint64_t y=manual_at(d,commands)->first;y!=x;y=manual_at(d,y)->next) {
                if(matches(d,y,text_field(d,x,"id")))goto bad;
                for(uint64_t a=manual_at(d,aliases)->first;a;a=manual_at(d,a)->next)if(matches(d,y,manual_at(d,a)->text))goto bad;
            }
        }
    }
    if(!def||!((programs==1&&!dispatchers&&!applets)||(!programs&&dispatchers==1&&applets&&user_equal(text_field(d,def,"kind"),"dispatcher"))))goto bad;
    return true;
    bad:d->error="invalid command bundle schema";return false;
}
uint64_t manual_select(const manual_document *d,const char *identity,const char *applet) {
    uint64_t commands=manual_field(d,1,"commands"),entry=0;
    for(uint64_t x=manual_at(d,commands)->first;x;x=manual_at(d,x)->next)if(matches(d,x,identity))entry=x;
    if(!entry||!applet)return entry;
    if(!user_equal(text_field(d,entry,"kind"),"dispatcher"))return 0;
    for(uint64_t x=manual_at(d,commands)->first;x;x=manual_at(d,x)->next)if(user_equal(text_field(d,x,"kind"),"applet")&&matches(d,x,applet))return x;
    return 0;
}
