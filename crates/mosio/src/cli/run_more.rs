//! The second half of `run`'s dispatch.

use super::*;

pub(super) fn dispatch_more(cli: &Cli) -> Result<Step> {
    let v: Value = match &cli.cmd {
        Cmd::Internal { cmd: InternalCmd::SeccompProfile { default_json } } => {
            crate::seccomp::run(default_json)?;
            return Ok(Step::Exit(true));
        }
        Cmd::Remote { cmd } => match cmd {
            RemoteCmd::Add { project, name, url } => {
                let added = remote::remote_add(project, name, url)?;
                if url.contains("/sync/") {
                    eprintln!("W_HUB_RETIRED: {HUB_RETIRED_NOTICE}");
                }
                added
            }
            RemoteCmd::List { project } => remote::remote_list(project)?,
            RemoteCmd::Rm { project, name } => remote::remote_rm(project, name)?,
            RemoteCmd::Serve { store, listen, token, hub } => {
                if *hub {
                    hub_serve::serve(store, listen)?;
                } else {
                    remote_serve::serve(store, listen, token.clone())?;
                }
                return Ok(Step::Exit(true));
            }
            RemoteCmd::HubMe { hub } => hub_client::me(hub)?,
            RemoteCmd::HubToken { root, user, grants } => hub_serve::new_token(root, user, grants)?,
        },
        Cmd::Push { project, remote, take, force, jobs, no_tags, json } => {
            let v =
                sync::push(project, remote.as_deref(), take.as_deref(), &sync::PushOpts { force: *force, jobs: *jobs, no_tags: *no_tags })?;
            if !*json {
                print!("{}", sync::push_text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Fetch { project, remote, no_tags, json } => {
            let v = sync::fetch(project, remote.as_deref(), *no_tags)?;
            if !*json {
                print!("{}", sync::fetch_text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Pull { project, cloud: true, json, .. } => {
            let v = crate::share::pull_cloud(&crate::share::Session::open()?, project)?;
            if !*json {
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Pull { project, remote, take, no_tags, json, .. } => {
            let v = sync::pull(project, remote.as_deref(), take.as_deref(), *no_tags)?;
            if !*json {
                print!("{}", sync::pull_text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Clone { url, dir, lazy_media, json } => {
            let v = sync::clone(url, dir, *lazy_media)?;
            if !*json {
                print!("{}", sync::clone_text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Fsck { project, json, quick, remote: Some(r) } => {
            let v = sync::fsck_remote(project, r, *quick)?;
            if !*json {
                print!("{}", sync::fsck_remote_text(&v));
                return Ok(Step::Exit(v["ok"].as_bool() == Some(true)));
            }
            v
        }
        Cmd::Fsck { project, json, quick, remote: None } => {
            let v = fsck::fsck(project, *quick)?;
            if !*json {
                print!("{}", fsck::fsck_text(&v));
                return Ok(Step::Exit(v["ok"].as_bool() == Some(true)));
            }
            v
        }
        Cmd::Gc { project, dry_run, json, expire, pack, prune_revisions, reflog_expire } => {
            let v = fsck::gc(
                project,
                &fsck::GcOpts {
                    dry_run: *dry_run,
                    expire: fsck::parse_expire(expire)?,
                    pack: *pack,
                    prune_revisions: *prune_revisions,
                    reflog_expire: fsck::parse_expire(reflog_expire)?,
                },
            )?;
            if !*json {
                print!("{}", fsck::gc_text(&v));
                return Ok(Step::Exit(v["ok"].as_bool() == Some(true)));
            }
            v
        }
        Cmd::Show { project, rev } => revision::Store::open(project)?.show(rev)?,
        Cmd::Preview { project, revision, scene, frames, at, progress, direct, out, r } => {
            let lock = lock_path(cli.lock.as_deref())?;
            let mut o = opts(r, true, false)?;
            o.direct_seek = *direct;
            let sink = progress.is_some().then(ProgressSink::start);
            o.progress = sink.as_ref().map(ProgressSink::emitter);
            let at = at.iter().map(|a| inspect::parse_at(a)).collect::<Result<Vec<_>>>()?;
            let res = at_revision(project, revision.as_deref(), out.as_deref(), |p, out| {
                inspect::preview(&lock, p, scene.as_deref(), frames.as_deref(), &at, out, &o)
            });
            if let Some(s) = &sink {
                s.finish();
            }
            res?
        }
        Cmd::Stills { project, revision, at, scene, direct, out, r } => {
            let lock = lock_path(cli.lock.as_deref())?;
            let mut o = opts(r, true, false)?;
            o.direct_seek = *direct;
            at_revision(project, revision.as_deref(), out.as_deref(), |p, out| inspect::stills(&lock, p, at, scene.as_deref(), out, &o))?
        }
        Cmd::ReviewSheet { project, out, ids, phone, phone_width, tile_width, columns, r } => {
            let a = review_sheet::Args { tile_width: *tile_width, columns: *columns, ids: *ids, phone: phone.then_some(*phone_width) };
            review_sheet::run(&lock_path(cli.lock.as_deref())?, project, out.as_deref(), &opts(r, true, false)?, &a)?
        }
        Cmd::Inspect { project, scene, out, no_crops, motion, jump_px, direct, r } => {
            anyhow::ensure!(jump_px.is_finite() && *jump_px > 0.0, "E_ARGS: --jump-px must be a positive number");
            let rv = inspect::Review { crops: !no_crops, motion: *motion, jump_px: *jump_px };
            let mut o = opts(r, true, false)?;
            o.direct_seek = *direct;
            inspect::inspect(&lock_path(cli.lock.as_deref())?, project, scene.as_deref(), out.as_deref(), &o, &rv)?
        }
        Cmd::ImportHyperframes { src, dst, fps } => hyperframes::import(src, dst, *fps)?,
        Cmd::Registry { op } => {
            // the toolchain lock is only for the older pack; namespaced items, publishing and skills do not need it
            let explicit = |id: &str| regns::is_explicit(id);
            let pack_free = match op {
                RegistryOp::Publish { .. }
                | RegistryOp::Status { .. }
                | RegistryOp::Remove(_)
                | RegistryOp::Remix { .. }
                | RegistryOp::Validate { .. }
                | RegistryOp::Build { .. } => true,
                RegistryOp::Show { id } | RegistryOp::Get { id, .. } => explicit(id),
                RegistryOp::Add(c) => c.names.iter().all(|n| explicit(n)),
                _ => false,
            };
            let lock = match lock_path(cli.lock.as_deref()) {
                Ok(l) => l,
                Err(_) if pack_free => PathBuf::new(),
                Err(e) => return Err(e),
            };
            match op {
                RegistryOp::Fetch { from } => registry::fetch(&lock, from.as_deref())?,
                RegistryOp::Search(c) => search_cmd(&lock, c)?,
                RegistryOp::List { category, page } => registry::list(&registry::Pack::open(&lock)?, category.as_deref(), *page)?,
                RegistryOp::Show { id } if id.starts_with('@') || id.contains('/') => regns::show(id)?,
                RegistryOp::Show { id } => registry::show(&registry::Pack::open(&lock)?, id)?,
                RegistryOp::Build { dir, out, homepage, json } => {
                    let v = regbuild::build(dir, out.as_deref(), homepage.as_deref())?;
                    if !*json {
                        print!("{}", regbuild::text(&v));
                        return Ok(Step::Exit(true));
                    }
                    v
                }
                RegistryOp::Publish { target, handle, dry_run, license, source, based_on, item, issuer, yes, json } => {
                    let v = regpublish::run(&regpublish::Args {
                        target,
                        handle: handle.as_deref(),
                        dry_run: *dry_run,
                        issuer: issuer.as_deref(),
                        license: license.as_deref(),
                        source: source.as_deref(),
                        based_on,
                        item: item.as_deref(),
                        yes: *yes,
                    })?;
                    if !*json {
                        print!("{}", regpublish::text(&v));
                        return Ok(Step::Exit(true));
                    }
                    v
                }
                RegistryOp::Validate { target, json } => {
                    let v = regbuild::validate(target)?;
                    if !*json {
                        print!("{}", regbuild::text(&v));
                        return Ok(Step::Exit(v["ok"] == true));
                    }
                    v
                }
                RegistryOp::Get { id, to, project, latest, json } => {
                    let cwd = std::path::Path::new(".");
                    let project = project.as_deref().or_else(|| cwd.join("mosio.json").is_file().then_some(cwd));
                    let v = regns::get(id, &regns::GetOpts { to: to.as_deref(), project, latest: *latest })?;
                    if !*json {
                        println!("{}", v["text"].as_str().unwrap_or(""));
                        if v["pinned"] == true {
                            eprintln!(
                                "pinned {} {} (sha256 {}): read from the project's snapshot",
                                id,
                                v["version"].as_str().unwrap_or(""),
                                v["sha256"].as_str().unwrap_or("")
                            );
                        }
                        if v["recorded"] == true {
                            eprintln!(
                                "recorded {id} {} in mosio.json (extensions.\"mosio.registry\")",
                                v["version"].as_str().unwrap_or("")
                            );
                        }
                        return Ok(Step::Exit(true));
                    }
                    v
                }
                RegistryOp::Add(c) => add_cmd(&lock, c)?,
                RegistryOp::Remove(c) => remove_cmd(c)?,
                RegistryOp::Remix { id, as_id, to, json } => {
                    let v = regpublish::remix(id, as_id, to.as_deref())?;
                    if !*json {
                        print!("{}", regpublish::text(&v));
                        return Ok(Step::Exit(true));
                    }
                    v
                }
                RegistryOp::Status { id, issuer } => {
                    let v = regpublish::status(id, issuer.as_deref())?;
                    print!("{}", regpublish::text(&v));
                    return Ok(Step::Exit(true));
                }
            }
        }
        Cmd::Add(c) => {
            let lock = match lock_path(cli.lock.as_deref()) {
                Ok(l) => l,
                Err(_) if c.names.iter().all(|n| regns::is_explicit(n)) => PathBuf::new(),
                Err(e) => return Err(e),
            };
            add_cmd(&lock, c)?
        }
        Cmd::Remove(c) => remove_cmd(c)?,
        Cmd::Install(c) => {
            let to = match &c.to {
                Some(p) => p.clone(),
                None => std::env::current_dir()?,
            };
            regskill::restore(&to, c.global)?
        }
        Cmd::Search(c) => search_cmd(&lock_path(cli.lock.as_deref())?, c)?,
        Cmd::Caps { project, blender_render_test, no_webgpu, gpu_profiles } => {
            caps_cmd(&lock_path(cli.lock.as_deref())?, project.as_deref(), *blender_render_test, *no_webgpu, *gpu_profiles)?
        }
        Cmd::Inspect3d { project, scene, frames, pick, all, render, dispose, direct, r } => {
            let o = opts(r, true, false)?;
            let frames = match frames {
                Some(f) => {
                    f.split(',').map(|x| x.trim().parse::<u32>()).collect::<Result<Vec<_>, _>>().context("E_FRAME_RANGE: --frames")?
                }
                None => vec![],
            };
            let mut picks = Vec::new();
            for pk in pick {
                let (x, y) = pk.split_once(',').context("--pick expects X,Y")?;
                picks.push((x.trim().parse::<f64>()?, y.trim().parse::<f64>()?));
            }
            let a = inspect3d::Args { scene, frames, picks, all: *all, render, dispose: *dispose, direct: *direct };
            inspect3d::run(&lock_path(cli.lock.as_deref())?, project, &a, &o)?
        }
        Cmd::Renders { project, render, frames, quality, status, timeout_s, retries, threads } => renders_cmd(
            &lock_path(cli.lock.as_deref())?,
            project,
            render.as_deref(),
            frames.as_deref(),
            quality,
            *status,
            *timeout_s,
            *retries,
            *threads,
        )?,
        Cmd::Assets3d { project, asset, prefix } => assets3d_cmd(project, asset.as_deref(), prefix.as_deref())?,
        Cmd::Oracle { cmd } => match cmd {
            OracleCmd::Hash { input, raw, out } => {
                let m = match raw {
                    Some(wh) => {
                        let (w, h) = wh.split_once('x').ok_or_else(|| anyhow::anyhow!("--raw expects WxH"))?;
                        oracle::hash_raw(input, w.parse()?, h.parse()?)?
                    }
                    None => oracle::hash_media(Path::new(input))?,
                };
                match out {
                    Some(p) => {
                        std::fs::write(p, serde_json::to_string_pretty(&m)?)?;
                        json!({ "ok": true, "out": p, "frames": m.frames.len(), "width": m.width, "height": m.height, "audio": m.audio_pcm.is_some() })
                    }
                    None => serde_json::to_value(&m)?,
                }
            }
            OracleCmd::Compare { a, b } => serde_json::to_value(oracle::compare(&oracle::load_manifest(a)?, &oracle::load_manifest(b)?))?,
            OracleCmd::Probe { input, fps, frames } => serde_json::to_value(oracle::probe_timing(input, *fps, *frames)?)?,
        },
        Cmd::Media { cmd: media_cli::MediaCmd::Sfx { cmd: sfx::SfxCmd::List { role, tag, json: false } } } => {
            print!("{}", sfx::list_text(&lock_path(cli.lock.as_deref())?, role.as_deref(), tag.as_deref())?);
            return Ok(Step::Exit(true));
        }
        Cmd::Models { cmd } => {
            let v = models::run(cmd, lock_path(cli.lock.as_deref()).ok().as_deref())?;
            if !cmd.json() {
                println!("{}", models::text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Media { cmd: media_cli::MediaCmd::Transcribe(a) } if !a.json => {
            print!("{}", transcript::text(&transcript::run(a, lock_path(cli.lock.as_deref()).ok().as_deref())?));
            return Ok(Step::Exit(true));
        }
        Cmd::Media { cmd } => media_cli::run(cmd, cli.lock.as_deref(), opts)?,
        Cmd::Notes { cmd } => notes::run(cmd, cli.lock.as_deref(), opts)?,
        Cmd::Agent { cmd: AgentCmd::Status { project, json, stale_after } } => {
            let v = agent_status::read(project, Some(*stale_after))?;
            if !*json {
                println!("{}", agent_status::text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        Cmd::Kit(a) => {
            let out = crate::kit_cmd::run(a)?;
            if !out.json {
                print!("{}", out.text);
                return Ok(Step::Exit(out.doc["ok"] != false));
            }
            out.doc
        }
        Cmd::Focus { project, json, stale_after } => {
            let v = focus::read(project, Some(*stale_after))?;
            if !*json {
                println!("{}", focus::text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        // every other command was matched by `dispatch`, which only hands on what it does not match
        _ => bail!("E_INTERNAL: no dispatch for this command"),
    };
    Ok(Step::Value(v))
}
