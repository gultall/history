/* Host parser tests use real userspace allocation/growth code with syscall
 * allocation stubs. No stub participates in guest demonstrations. */
#include <assert.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include "../payloads/shell/shell.h"
static long fail_after=-1,live;
int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(n==3) {
        if(fail_after==0)return -12;
        if(fail_after>0)fail_after--;
        void *p=malloc(b);
        if(!p)return -12;
        live++;
        return (int64_t)(uintptr_t)p;
    }
    if(n==4) {
        free((void*)(uintptr_t)a);
        live--;
        return 0;
    }
    assert(0);
    return -1;
}
static void cleanup(lexed *l,simple_command *a,expanded_command *e) {
    user_free(&l->parts);
    user_free(&l->tokens);
    user_free(&a->words);
    user_free(&e->strings);
    user_free(&e->arguments);
    user_free(&e->assignments);
    assert(live==0);
}
static void parsed(const char *s,unsigned status,unsigned count,const char **want) {
    lexed l= {
        0
    };
    simple_command a= {
        0
    };
    expanded_command e= {
        0
    };
    uint64_t bad=0;
    assert(shell_lex((void*)s,strlen(s),&l));
    assert(shell_parse(&l,&a,&bad));
    assert(shell_expand(&a,status,&(gultall_environment){0},&e));
    assert(argument_count(&e)==count);
    for(unsigned i=0;i<count;i++)assert(strcmp(argument(&e,i),want[i])==0);
    cleanup(&l,&a,&e);
}
int main(void) {
    {
        const unsigned char invalid[]={'x','\\',0};
        lexed l={0};simple_command a={0};expanded_command e={0};
        assert(!shell_lex(invalid,sizeof invalid,&l));
        cleanup(&l,&a,&e);
        const unsigned char newline[]={'x','\\','\n'};
        assert(!shell_lex(newline,sizeof newline,&l));
        cleanup(&l,&a,&e);
    }
    const char *want[]= {
        "echo","a b","","","x y","$?","7","a7b","$?","one\\q"
    };
    parsed("echo 'a b' '' \"\" x\\ y '$?' \"$?\" a$?b \\$? \"one\\q\"",7,10,want);
    {
        const char line[]="echo ~ ~/file '~' \\~ ~user";
        const char *home_words[]={"echo","/some home","/some home/file","~","~","~user"};
        gultall_environment env={0};
        lexed l={0};simple_command a={0};expanded_command e={0};uint64_t bad=0;
        assert(gultall_env_set(&env,"HOME",4,"/some home",10)==0);
        assert(shell_lex((const unsigned char*)line,sizeof line-1,&l));
        assert(shell_parse(&l,&a,&bad));
        assert(shell_expand(&a,0,&env,&e));
        assert(argument_count(&e)==sizeof home_words/sizeof *home_words);
        for(uint64_t i=0;i<argument_count(&e);i++)assert(strcmp(argument(&e,i),home_words[i])==0);
        gultall_env_clear(&env);
        cleanup(&l,&a,&e);
    }
    parsed(" \t ",0,0,0);
    for(unsigned i=0;i<6;i++) {
        const char *s=(const char*[]) {
            "echo '","echo \\","echo \"", "echo ${HOME:-x}", "echo `x`", "echo $(x)"
        }
        [i];
        lexed l= {
            0
        };
        simple_command a= {
            0
        };
        expanded_command e= {
            0
        };
        assert(!shell_lex((void*)s,strlen(s),&l));
        assert(l.error);
        cleanup(&l,&a,&e);
    }
    lexed l= {
        0
    };
    simple_command a= {
        0
    };
    expanded_command e= {
        0
    };
    uint64_t bad=0;
    assert(shell_lex((void*)"write /bad x | echo",19,&l));
    assert(!shell_parse(&l,&a,&bad));
    assert(bad==13);
    cleanup(&l,&a,&e);
    assert(shell_lex((void*)"echo 'a' \\x",11,&l));
    word_part *parts=(void*)l.parts.data;
    bool single=false,escaped=false;
    for(uint64_t i=0;i<l.parts.length/sizeof *parts;i++) {
        assert(parts[i].span.end>parts[i].span.begin);
        single|=parts[i].quote==QUOTE_SINGLE;
        escaped|=parts[i].escaped;
    }
    assert(single&&escaped);
    cleanup(&l,&a,&e);
    // Fail every allocation in the processing chain, including long-token growth.
    char line[20001];
    memset(line,'x',sizeof line-1);
    line[sizeof line-1]=0;
    bool success=false;
    for(long n=0;n<32;n++) {
        fail_after=n;
        l=(lexed) {
            0
        };
        a=(simple_command) {
            0
        };
        e=(expanded_command) {
            0
        };
        if(shell_lex((void*)line,20000,&l)&&shell_parse(&l,&a,&bad)&&shell_expand(&a,255,&(gultall_environment){0},&e))success=true;
        cleanup(&l,&a,&e);
        if(success)break;
    }
    assert(success);
    fail_after=-1;
    // Parameter fragments preserve quoting and split only expansion bytes.
    gultall_environment vars={0};
    assert(gultall_env_set(&vars,"V",1,"  a b  ",7)==0);
    assert(gultall_env_set(&vars,"EMPTY",5,"",0)==0);
    const char *expanded[]={"echo","a","b","  a b  ","","x","a","b","y","$V","$V","  a b  =z"};
    const char *input="echo $V \"$V\" \"$MISSING\" $EMPTY x${V}y '$V' \\$V \"${V}=z\"";
    assert(shell_lex((void*)input,strlen(input),&l)&&shell_parse(&l,&a,&bad));
    assert(shell_expand(&a,0,&vars,&e));
    assert(argument_count(&e)==sizeof expanded/sizeof *expanded);
    for(uint64_t i=0;i<argument_count(&e);i++)assert(!strcmp(argument(&e,i),expanded[i]));
    gultall_env_clear(&vars);cleanup(&l,&a,&e);
    input="A=' a b ' B= echo A=x";
    assert(shell_lex((void*)input,strlen(input),&l)&&shell_parse(&l,&a,&bad));
    assert(shell_expand(&a,0,&vars,&e));
    assert(argument_count(&e)==2&&!strcmp(argument(&e,1),"A=x"));
    gultall_arg *assignments=(void*)e.assignments.data;
    assert(e.assignments.length==2*sizeof *assignments);
    assert(!strcmp((void*)assignments[0].address,"A= a b "));
    assert(!strcmp((void*)assignments[1].address,"B="));
    cleanup(&l,&a,&e);
    const char *unsupported[]={"echo ${}","echo ${A:-x}","echo ${A+x}","echo ${A", "echo $1", "echo $$", "echo $()"};
    for(unsigned i=0;i<sizeof unsupported/sizeof *unsupported;i++) {
        assert(!shell_lex((void*)unsupported[i],strlen(unsupported[i]),&l));cleanup(&l,&a,&e);
    }
    input="1A=x true";
    assert(shell_lex((void*)input,strlen(input),&l));
    assert(!shell_parse(&l,&a,&bad)&&bad==0);cleanup(&l,&a,&e);
    puts("M13a lexer/parser/expansion/rollback PASS");
}
