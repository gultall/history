#include "markdown.h"
typedef struct { unsigned char fg,bg,bold; } style;
typedef struct { unsigned char text[4],bytes; style s; bool literal; } cell;
typedef struct { const char *p; uint64_t n; } slice;
typedef struct {
    user_buffer *out;
    uint64_t width;
    bool rich;
    style current;
    markdown_error *error;
    const char *source;
    markdown_rows *rows;
    uint64_t cell;
} renderer;
typedef struct { uint64_t start,count; unsigned align; } field;
static const style normal={16,16,0};
static bool add(user_buffer *b,const char *s) { return user_append(b,s,user_strlen(s)); }
static bool equal(slice s,const char *text) {
    uint64_t n=user_strlen(text);if(s.n!=n)return false;
    for(uint64_t i=0;i<n;i++)if(s.p[i]!=text[i])return false;
    return true;
}
static bool bad(renderer *r,const char *p,const char *why) {
    if(r->error){r->error->message=why;r->error->offset=(uint64_t)(p-r->source);}return false;
}
static bool append_cell(user_buffer *b,const unsigned char *p,unsigned n,style s) {
    cell c={.bytes=n,.s=s};for(unsigned i=0;i<n;i++)c.text[i]=p[i];
    return user_append(b,&c,sizeof c);
}
static bool ascii(user_buffer *b,unsigned char c,style s) {return append_cell(b,&c,1,s);}
static bool escaped(user_buffer *b,unsigned c,style s) {
    const char hex[]="0123456789abcdef";unsigned char v[]={'\\','x',hex[c>>4],hex[c&15]};
    for(unsigned i=0;i<4;i++)if(!ascii(b,v[i],s))return false;return true;
}
static bool content(renderer *r,user_buffer *b,slice text,style s) {
    const unsigned char *p=(const void*)text.p;uint64_t i=0;
    while(i<text.n) {
        unsigned c=p[i++];
        if(c=='\t'){for(unsigned j=0;j<4;j++)if(!ascii(b,' ',s))return false;}
        else if(c<32||c==127){if(!escaped(b,c,s))return false;}
        else if(c==0xc2&&i<text.n&&p[i]>=0x80&&p[i]<=0x9f){if(!escaped(b,p[i++],s))return false;}
        else if(c<128){if(!ascii(b,c,s))return false;}
        else {
            unsigned n=c<0xe0?2:c<0xf0?3:4;
            if(n-1>text.n-i)return bad(r,text.p+i-1,"invalid UTF-8");
            if(r->rich){if(!ascii(b,'?',s))return false;}
            else if(!append_cell(b,p+i-1,n,s))return false;
            i+=n-1;
        }
    }return true;
}
static bool literal_content(renderer *r,user_buffer *b,slice text,style s) {
    uint64_t start=b->length/sizeof(cell);
    if(!content(r,b,text,s))return false;
    cell *p=(cell*)b->data;
    for(uint64_t i=start;i<b->length/sizeof(cell);i++)p[i].literal=true;
    return true;
}
static slice trim(slice s) {
    while(s.n&&(s.p[0]==' '||s.p[0]=='\t')){s.p++;s.n--;}
    while(s.n&&(s.p[s.n-1]==' '||s.p[s.n-1]=='\t'||s.p[s.n-1]=='\r'))s.n--;
    return s;
}
static int color(slice s) {
    static const char *const names[]={"black","red","green","yellow","blue","magenta","cyan","white","bright-black","bright-red","bright-green","bright-yellow","bright-blue","bright-magenta","bright-cyan","bright-white","default"};
    for(unsigned i=0;i<17;i++)if(equal(s,names[i]))return i;return -1;
}
static bool attributes(renderer *r,slice s,style inherited,style *result) {
    style semantic=inherited;int fg=-1,bg=-1;bool klass=false;
    while((s=trim(s)).n) {
        uint64_t i=0;bool dot=s.p[0]=='.';if(dot)i++;
        uint64_t start=i;
        while(i<s.n&&((s.p[i]>='a'&&s.p[i]<='z')||(s.p[i]>='A'&&s.p[i]<='Z')||(s.p[i]>='0'&&s.p[i]<='9')||s.p[i]=='-'||s.p[i]=='_'))i++;
        if(i==start)return bad(r,s.p,"invalid attribute name");
        slice key={s.p+start,i-start};
        if(dot) {
            if(klass)return bad(r,s.p,"only one semantic class is allowed");klass=true;
            if(equal(key,"tip"))semantic.fg=6;
            if(equal(key,"warning")){semantic.fg=11;semantic.bold=1;}
            if(equal(key,"error")){semantic.fg=9;semantic.bold=1;}
        } else {
            if(i==s.n||s.p[i++]!='=')return bad(r,s.p,"expected attribute value");
            char quote=0;if(i<s.n&&(s.p[i]=='\"'||s.p[i]=='\''))quote=s.p[i++];
            start=i;
            while(i<s.n&&(quote?s.p[i]!=quote:s.p[i]!=' '&&s.p[i]!='\t'))i++;
            slice value={s.p+start,i-start};
            if(!value.n||(quote&&(i==s.n||s.p[i++]!=quote)))return bad(r,s.p,"unclosed or empty attribute value");
            if(equal(key,"fg")||equal(key,"bg")) {
                int c=color(value);if(c<0)return bad(r,value.p,"invalid ANSI color");
                int *dest=equal(key,"fg")?&fg:&bg;
                if(*dest>=0)return bad(r,s.p,"duplicate color attribute");*dest=c;
            }
        }
        if(i<s.n&&s.p[i]!=' '&&s.p[i]!='\t')return bad(r,s.p+i,"expected attribute separator");
        s.p+=i;s.n-=i;
    }
    if(fg>=0)semantic.fg=fg;if(bg>=0)semantic.bg=bg;*result=semantic;return true;
}
static bool punctuation(char c) {return (c>=33&&c<=47)||(c>=58&&c<=64)||(c>=91&&c<=96)||(c>=123&&c<=126);}
/* Find structural delimiters without interpreting escaped/code punctuation. */
static uint64_t bracket_end(slice s,uint64_t begin) {
    uint64_t nesting=1;
    for(uint64_t i=begin+1;i<s.n;i++) {
        if(s.p[i]=='\\'&&i+1<s.n){i++;continue;}
        if(s.p[i]=='`'){i++;while(i<s.n&&s.p[i]!='`')i++;if(i==s.n)return s.n;continue;}
        if(s.p[i]=='[')nesting++;
        if(s.p[i]==']'&&!--nesting)return i;
    }
    return s.n;
}
static uint64_t suffix_end(slice s,uint64_t begin) {
    bool attrs=s.p[begin]=='{';uint64_t nesting=1;char quote=0;
    for(uint64_t i=begin+1;i<s.n;i++) {
        char c=s.p[i];
        if(c=='\\'&&i+1<s.n){i++;continue;}
        if(attrs) {
            if(quote){if(c==quote)quote=0;continue;}
            if(c=='\"'||c=='\''){quote=c;continue;}
            if(c=='}')return i;
        } else {
            if(c=='(')nesting++;
            if(c==')'&&!--nesting)return i;
        }
    }
    return s.n;
}
static bool inline_text(renderer *r,user_buffer *b,slice s,style st,unsigned depth) {
    if(depth>16)return bad(r,s.p,"inline nesting exceeds 16");
    for(uint64_t i=0;i<s.n;) {
        if(s.p[i]=='\\'&&i+1<s.n&&punctuation(s.p[i+1])) {
            if(!content(r,b,(slice){s.p+i+1,1},st))return false;i+=2;continue;
        }
        if(s.p[i]=='`') {
            uint64_t end=i+1;while(end<s.n&&s.p[end]!='`')end++;
            if(end==s.n)return bad(r,s.p+i,"unclosed inline code");
            style code=st;code.fg=6;
            if(!literal_content(r,b,(slice){s.p+i+1,end-i-1},code))return false;i=end+1;continue;
        }
        if(s.p[i]=='*'&&i+1<s.n&&s.p[i+1]=='*') {
            uint64_t end=i+2;
            while(end+1<s.n) {
                if(s.p[end]=='\\'&&end+1<s.n){end+=2;continue;}
                if(s.p[end]=='`') {
                    end++;while(end<s.n&&s.p[end]!='`')end++;
                    if(end<s.n)end++;continue;
                }
                if(s.p[end]=='[') {
                    uint64_t close=bracket_end(s,end);
                    if(close<s.n) {
                        if(close+1<s.n&&(s.p[close+1]=='{'||s.p[close+1]=='('))close=suffix_end(s,close+1);
                        end=close<s.n?close+1:s.n;continue;
                    }
                }
                if(s.p[end]=='*'&&s.p[end+1]=='*')break;end++;
            }
            if(end+1>=s.n)return bad(r,s.p+i,"unclosed bold");
            style bold=st;bold.bold=1;
            if(!inline_text(r,b,(slice){s.p+i+2,end-i-2},bold,depth+1))return false;i=end+2;continue;
        }
        // Images are unsupported literal text, including their bracket syntax.
        bool image=s.p[i]=='!'&&i+1<s.n&&s.p[i+1]=='[';
        if(s.p[i]=='['||image) {
            uint64_t begin=i+(image?1:0),end=bracket_end(s,begin);
            if(end<s.n&&end+1<s.n&&(s.p[end+1]=='('||s.p[end+1]=='{')) {
                char close=s.p[end+1]=='('?')':'}';uint64_t last=suffix_end(s,end+1);
                if(last==s.n) {
                    if(image)return content(r,b,(slice){s.p+i,s.n-i},st);
                    return bad(r,s.p+i,"unclosed link or attributes");
                }
                if(image) {if(!content(r,b,(slice){s.p+i,last-i+1},st))return false;}
                else {
                    style nested=st;
                    if(close=='}'&&!attributes(r,(slice){s.p+end+2,last-end-2},st,&nested))return false;
                    if(!inline_text(r,b,(slice){s.p+begin+1,end-begin-1},nested,depth+1))return false;
                    if(close==')') {
                        slice label={s.p+begin+1,end-begin-1},target={s.p+end+2,last-end-2};
                        bool same=label.n==target.n;
                        for(uint64_t j=0;same&&j<label.n;j++)same=label.p[j]==target.p[j];
                        if(!same&&(!content(r,b,(slice){" (",2},st)||!content(r,b,target,st)||!ascii(b,')',st)))return false;
                    }
                }
                i=last+1;continue;
            }
        }
        uint64_t n=1;unsigned char c=s.p[i];if(c>=128)n=c<0xe0?2:c<0xf0?3:4;
        if(n>s.n-i)return bad(r,s.p+i,"invalid UTF-8");
        if(!content(r,b,(slice){s.p+i,n},st))return false;i+=n;
    }return true;
}
static bool style_equal(style a,style b) {return a.fg==b.fg&&a.bg==b.bg&&a.bold==b.bold;}
static bool set_style(renderer *r,style s) {
    if(!r->rich||style_equal(s,r->current))return true;
    char seq[32];unsigned n=0;seq[n++]='\x1b';seq[n++]='[';seq[n++]='0';
    unsigned codes[3]={s.bold?1:22,s.fg==16?39:s.fg<8?30+s.fg:90+s.fg-8,s.bg==16?49:s.bg<8?40+s.bg:100+s.bg-8};
    for(unsigned i=0;i<3;i++){seq[n++]=';';if(codes[i]>=10)seq[n++]='0'+codes[i]/10;seq[n++]='0'+codes[i]%10;}
    seq[n++]='m';if(!user_append(r->out,seq,n))return false;r->current=s;return true;
}
static bool cells(renderer *r,const cell *p,uint64_t n) {
    for(uint64_t i=0;i<n;i++)if(!set_style(r,p[i].s)||!user_append(r->out,p[i].text,p[i].bytes))return false;return true;
}
static void next_block(renderer *r) {
    if(r->rows)r->rows->block++;
    r->cell=0;
}
static bool newline(renderer *r) {
    if(r->rows) {
        markdown_position position={r->rows->block,r->cell};
        if(!user_append(&r->rows->positions,&position,sizeof position))return false;
    }
    return set_style(r,normal)&&add(r->out,"\n");
}
bool markdown_blank_row(user_buffer *out,markdown_rows *rows) {
    renderer r={.out=out,.rows=rows};
    next_block(&r);
    return newline(&r);
}
static bool spaces(renderer *r,uint64_t n) {
    if(!set_style(r,normal))return false;
    for(uint64_t i=0;i<n;i++)if(!add(r->out," "))return false;return true;
}
static bool is_space(cell c) {return !c.literal&&c.bytes==1&&c.text[0]==' ';}
/* Consume at least one cell. Word boundaries preferred, overlong words split. */
static uint64_t take(const cell *p,uint64_t n,uint64_t width,bool words) {
    if(n<=width)return n;
    if(words){for(uint64_t i=width;i>0;i--)if(is_space(p[i]))return i;}
    return width;
}
static bool wrap(renderer *r,const cell *p,uint64_t n,bool words,uint64_t indent) {
    if(indent>=r->width)indent=0;uint64_t width=r->width-indent;
    if(!n)return spaces(r,indent)&&newline(r);
    do {
        uint64_t k=take(p,n,width,words);
        if(!spaces(r,indent)||!cells(r,p,k)||!newline(r))return false;
        const cell *before=p;
        p+=k;n-=k;if(words)while(n&&is_space(*p)){p++;n--;}
        r->cell+=(uint64_t)(p-before);
    }while(n);return true;
}
static bool render_inline(renderer *r,slice s,style st,uint64_t indent) {
    user_buffer b={0};bool ok=inline_text(r,&b,s,st,0)&&wrap(r,(cell*)b.data,b.length/sizeof(cell),true,indent);user_free(&b);return ok;
}
static slice line(const char **at) {
    const char *start=*at;while(**at&&**at!='\n')(*at)++;
    slice s={start,(uint64_t)(*at-start)};if(**at)(*at)++;return s;
}
static bool pipe(slice s) {
    for(uint64_t i=0;i<s.n;i++) {
        if(s.p[i]=='\\'&&i+1<s.n){i++;continue;}
        if(s.p[i]=='`'){i++;while(i<s.n&&s.p[i]!='`')i++;continue;}
        if(s.p[i]=='|')return true;
    }return false;
}
static bool split(slice s,user_buffer *parts) {
    s=trim(s);if(s.n&&s.p[0]=='|'){s.p++;s.n--;}
    if(s.n&&s.p[s.n-1]=='|') {
        uint64_t slash=0;for(uint64_t i=s.n-1;i&&s.p[i-1]=='\\';i--)slash++;
        if(!(slash%2))s.n--;
    }
    uint64_t start=0;
    for(uint64_t i=0;i<=s.n;i++) {
        if(i<s.n&&s.p[i]=='\\'&&i+1<s.n){i++;continue;}
        if(i<s.n&&s.p[i]=='`'){i++;while(i<s.n&&s.p[i]!='`')i++;if(i<s.n)continue;}
        if(i==s.n||s.p[i]=='|') {
            slice v=trim((slice){s.p+start,i-start});if(!user_append(parts,&v,sizeof v))return false;start=i+1;
        }
    }return true;
}
static bool table(renderer *r,slice header,const char **at) {
    user_buffer fields={0},glyphs={0},parts={0},widths={0},positions={0};bool ok=false;
    if(!user_grow(&glyphs,sizeof(cell))||!split(header,&parts))goto done;
    uint64_t columns=parts.length/sizeof(slice);
    const char *delimiter_at=*at;slice delimiter=line(at);user_buffer delimiters={0};
    if(!split(delimiter,&delimiters)){user_free(&delimiters);goto done;}
    if(delimiters.length!=parts.length){bad(r,delimiter_at,"table delimiter column count");user_free(&delimiters);goto done;}
    for(uint64_t i=0;i<columns;i++) {
        slice s=((slice*)delimiters.data)[i];unsigned align=0;
        if(s.n&&s.p[0]==':'){align=1;s.p++;s.n--;}
        if(s.n&&s.p[s.n-1]==':'){align=align?2:3;s.n--;}
        if(s.n<3){bad(r,delimiter_at,"table delimiter needs three hyphens");user_free(&delimiters);goto done;}
        for(uint64_t j=0;j<s.n;j++)if(s.p[j]!='-'){bad(r,delimiter_at,"invalid table delimiter");user_free(&delimiters);goto done;}
        field f={.align=align};if(!user_append(&fields,&f,sizeof f)){user_free(&delimiters);goto done;}
    }
    user_free(&delimiters);
    for(uint64_t row=0;;row++) {
        for(uint64_t col=0;col<columns;col++) {
            field entry={.start=glyphs.length/sizeof(cell),.align=((field*)fields.data)[col].align};style st=normal;st.bold=row==0;
            if(!inline_text(r,&glyphs,((slice*)parts.data)[col],st,0))goto done;
            entry.count=glyphs.length/sizeof(cell)-entry.start;
            if(row==0)((field*)fields.data)[col]=entry;
            else if(!user_append(&fields,&entry,sizeof entry))goto done;
        }
        const char *look=*at;slice next=line(&look);
        if(!trim(next).n||!pipe(next))break;
        parts.length=0;if(!split(next,&parts))goto done;
        if(parts.length/sizeof(slice)!=columns){bad(r,next.p,"table row column count");goto done;}
        *at=look;
    }
    {
        field *f=(field*)fields.data;cell *g=(cell*)glyphs.data;uint64_t count=fields.length/sizeof(field),natural=0;
        bool vertical=columns>r->width/3+(r->width%3+2)/3; // one cell plus two separator cells
        for(uint64_t c=0;c<columns;c++) {
            uint64_t w=1;for(uint64_t i=c;i<count;i+=columns)if(f[i].count>w)w=f[i].count;
            if(natural>UINT64_MAX-w)goto done;natural+=w;
            if(!user_append(&widths,&w,sizeof w))goto done;
            uint64_t zero=0;if(!user_append(&positions,&zero,sizeof zero))goto done;
        }
        if(vertical) {
            next_block(r); // The table header exists in both layouts.
            for(uint64_t row=columns;row<count;row+=columns) {
                next_block(r);
                for(uint64_t col=0;col<columns;col++) {
                    if(!wrap(r,g+f[col].start,f[col].count,true,0))goto done;
                    if(!wrap(r,g+f[row+col].start,f[row+col].count,true,2))goto done;
                }
            }
            // Header-only tables still retain their labels.
            if(count==columns)for(uint64_t col=0;col<columns;col++)if(!wrap(r,g+f[col].start,f[col].count,true,0))goto done;
        } else {
            uint64_t available=r->width-2*(columns-1),*w=(uint64_t*)widths.data;
            if(natural>available) {
                uint64_t remaining=available;
                for(uint64_t col=0;col<columns;col++){uint64_t share=remaining/(columns-col);if(w[col]>share)w[col]=share;remaining-=w[col];}
                for(uint64_t col=0;remaining&&col<columns;col++) {uint64_t want=1;for(uint64_t i=col;i<count;i+=columns)if(f[i].count>want)want=f[i].count;
                    uint64_t extra=want-w[col];if(extra>remaining)extra=remaining;w[col]+=extra;remaining-=extra;}
            }
            for(uint64_t row=0;row<count;row+=columns) {
                next_block(r);
                uint64_t *pos=(uint64_t*)positions.data;for(uint64_t c=0;c<columns;c++)pos[c]=0;
                bool more;
                do {
                    more=false;
                    for(uint64_t c=0;c<columns;c++) {
                        field v=f[row+c];uint64_t remain=v.count-pos[c];const cell *start=g+v.start+pos[c];
                        uint64_t n=take(start,remain,w[c],true),padding=w[c]-n;
                        unsigned align=f[c].align;uint64_t left=align==3?padding:align==2?padding/2:0;
                        if(!spaces(r,left)||!cells(r,start,n)||!spaces(r,padding-left))goto done;
                        pos[c]+=n;while(pos[c]<v.count&&is_space(g[v.start+pos[c]]))pos[c]++;
                        if(pos[c]<v.count)more=true;
                        if(c+1<columns&&!add(r->out," |"))goto done;
                    }
                    if(!newline(r))goto done;
                }while(more);
            }
        }
    }
    ok=true;
    done:user_free(&positions);user_free(&widths);user_free(&parts);user_free(&glyphs);user_free(&fields);return ok;
}
static bool list_prefix(slice s,uint64_t *n) {
    if(s.n>=2&&(s.p[0]=='-'||s.p[0]=='*'||s.p[0]=='+')&&s.p[1]==' '){*n=2;return true;}
    uint64_t i=0;while(i<s.n&&s.p[i]>='0'&&s.p[i]<='9')i++;
    if(i&&i+1<s.n&&s.p[i]=='.'&&s.p[i+1]==' '){*n=i+2;return true;}return false;
}
static bool fence(slice s) {return s.n>=3&&s.p[0]=='`'&&s.p[1]=='`'&&s.p[2]=='`';}
static bool blocks(renderer *r,const char *text) {
    const char *at=text;
    while(*at) {
        slice s=trim(line(&at));
        if(pipe(s)&&!fence(s)) {if(!table(r,s,&at))return false;continue;}
        next_block(r);
        if(!s.n){if(!newline(r))return false;continue;}
        if(fence(s)) {
            if(s.n>3) {
                user_buffer label={0};
                bool ok=content(r,&label,(slice){s.p+3,s.n-3},normal)&&wrap(r,(cell*)label.data,label.length/sizeof(cell),false,0);
                user_free(&label);if(!ok)return false;
            }
            bool closed=false;
            while(*at) {
                slice code=line(&at);if(equal(trim(code),"```")){closed=true;break;}
                next_block(r);
                user_buffer b={0};style st=normal;st.fg=6;
                bool ok=literal_content(r,&b,code,st)&&wrap(r,(cell*)b.data,b.length/sizeof(cell),false,0);user_free(&b);if(!ok)return false;
            }
            if(!closed)return bad(r,s.p,"unclosed fenced code");continue;
        }
        uint64_t heading=0;while(heading<s.n&&s.p[heading]=='#')heading++;
        if(heading&&heading<=6&&heading<s.n&&s.p[heading]==' ') {
            style st=normal;st.bold=1;st.fg=4;
            if(!render_inline(r,(slice){s.p+heading+1,s.n-heading-1},st,0))return false;continue;
        }
        uint64_t prefix;
        if(list_prefix(s,&prefix)) {
            // Prefix participates in the first line; continuation lines indent.
            user_buffer b={0};bool ok=content(r,&b,(slice){s.p,prefix},normal)&&inline_text(r,&b,(slice){s.p+prefix,s.n-prefix},normal,0);
            if(ok) {
                cell *p=(cell*)b.data;uint64_t n=b.length/sizeof(cell),k=take(p,n,r->width,true);
                const cell *before=p;
                ok=cells(r,p,k)&&newline(r);p+=k;n-=k;while(n&&is_space(*p)){p++;n--;}
                r->cell=(uint64_t)(p-before);
                if(ok&&n)ok=wrap(r,p,n,true,prefix);
            }
            user_free(&b);if(!ok)return false;continue;
        }
        user_buffer paragraph={0};bool ok=user_append(&paragraph,s.p,s.n);
        while(ok&&*at) {
            const char *look=at;slice next=trim(line(&look));uint64_t ignored;
            if(!next.n||fence(next)||pipe(next)||list_prefix(next,&ignored)||next.p[0]=='#')break;
            ok=add(&paragraph," ")&&user_append(&paragraph,next.p,next.n);at=look;
        }
        // Inline parsing uses borrowed source offsets for diagnostics. Paragraph
        // joining needs a temporary string; map failures to the block's start.
        if(ok) {
            const char *source=r->source;r->source=(char*)paragraph.data;
            ok=render_inline(r,(slice){(char*)paragraph.data,paragraph.length},normal,0);
            r->source=source;if(!ok&&r->error&&r->error->message)r->error->offset=s.p-source;
        }
        user_free(&paragraph);if(!ok)return false;
    }return true;
}
bool markdown_render(const char *text,uint64_t width,bool rich,user_buffer *out,markdown_error *error) {
    return markdown_render_rows(text,width,rich,out,error,0);
}
bool markdown_render_rows(const char *text,uint64_t width,bool rich,user_buffer *out,markdown_error *error,markdown_rows *rows) {
    if(error)*error=(markdown_error){0};
    if(!width)return false;
    renderer r={out,width,rich,normal,error,text,rows,0};return blocks(&r,text)&&set_style(&r,normal);
}
bool markdown_literal(const char *text,uint64_t width,bool rich,bool bold,user_buffer *out) {
    return markdown_literal_rows(text,width,rich,bold,out,0);
}
bool markdown_literal_rows(const char *text,uint64_t width,bool rich,bool bold,user_buffer *out,markdown_rows *rows) {
    if(!width)return false;renderer r={out,width,rich,normal,0,text,rows,0};const char *at=text;
    while(*at) {
        next_block(&r);
        slice s=line(&at);user_buffer b={0};style st=normal;st.bold=bold;
        bool ok=content(&r,&b,s,st)&&wrap(&r,(cell*)b.data,b.length/sizeof(cell),true,0);user_free(&b);if(!ok)return false;
    }return set_style(&r,normal);
}
