job "tvn24.pl" {
  title       = "TVN24"
  description = "TVN24, Polish news television's site"
  lang        = "pl"
  enabled     = false
  schedule    = "56 20 * * *"
  domains     = ["tvn24.pl"]
  start_urls  = ["https://tvn24.pl/najnowsze.xml", "https://tvn24.pl/najnowsze"]

  rule {
    id            = "feed"
    hosts         = ["tvn24.pl"]
    allow         = ["^/najnowsze\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["tvn24.pl", "konkret24.tvn24.pl"]
    allow         = ["^/([a-z0-9-]+/){1,2}[a-z0-9-]+-st\\d+(\\?source=rss)?$"]
    deny          = ["^/plus/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["tvn24.pl"]
    allow         = ["^/[a-z0-9-]+$"]
    deny          = ["^/(plus|placeholder|quizy|temat)$"]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "main h1.Title:not(.hidden)"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "main p[data-paragraph]"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].articleBody"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
