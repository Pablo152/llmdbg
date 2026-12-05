/* A counted node pointer kept outside the name tree (see tree.h). */
#ifndef RRC_NREF_H
#define RRC_NREF_H

struct node;

struct nref {
	struct node *node;
};

#endif
